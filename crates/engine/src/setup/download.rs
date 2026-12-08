//! Downloads the first-run files: resumable (HTTP Range), checked with SHA-256, wheels unpacked.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};

pub use super::manifest::GIB;
use super::manifest::{record_installed, Item, Unpack};

const SITE_CHANGED: &str = "Um dos sites de download mudou. Avise quem te mandou o programa.";
const CANCELLED: &str = "cancelado";
/// Progress is emitted at most this often (and on every phase change).
const EMIT_EVERY: Duration = Duration::from_millis(100);

fn corrupt(label: &str) -> String {
    format!("O arquivo {label} veio corrompido. Tente de novo mais tarde.")
}

fn no_space(short: u64) -> String {
    format!("Falta espaço no disco: libere {} GB e tente de novo.", short.div_ceil(GIB).max(1))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Phase {
    Downloading,
    Verifying,
    Unpacking,
    /// No answer from the network: waiting `retry`, then trying again.
    Offline,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// Bytes of all the items together.
    pub done: u64,
    pub total: u64,
    /// The item being worked on (PT-BR).
    pub label: String,
    pub phase: Phase,
}

pub struct Downloader {
    /// The data root (`DataDir`): `.part` files go in `downloads/`, items where the manifest says.
    pub root: PathBuf,
    /// Wait between tries when offline.
    pub retry: Duration,
    /// No bytes for this long = offline.
    pub stall: Duration,
    pub free_space: Box<dyn Fn(&Path) -> u64 + Send + Sync>,
}

/// Why a run stopped early.
enum Stop {
    Cancel,
    Fail(String),
}

/// How one HTTP request ended.
enum Attempt {
    /// The `.part` holds the whole response.
    Complete,
    /// The server answered a different range than asked: start the file over.
    Restart,
    Offline,
}

/// What the request thread hands over.
enum Msg {
    Head { status: u16, range_start: Option<u64> },
    Data(Vec<u8>),
    End,
    Error,
}

struct Reporter<'a> {
    p: Progress,
    /// Bytes of the items already installed in this run.
    base: u64,
    last: Option<Instant>,
    sink: &'a mut dyn FnMut(&Progress),
}

impl Reporter<'_> {
    fn phase(&mut self, phase: Phase) {
        if self.p.phase != phase || self.last.is_none() {
            self.p.phase = phase;
            self.emit();
        }
    }

    fn bytes(&mut self, current: u64) {
        self.p.done = self.base + current;
        if self.last.is_none_or(|t| t.elapsed() >= EMIT_EVERY) {
            self.emit();
        }
    }

    fn emit(&mut self) {
        self.last = Some(Instant::now());
        (self.sink)(&self.p);
    }
}

fn len_of(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn is_disk_full(e: &io::Error) -> bool {
    // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
    matches!(e.raw_os_error(), Some(39) | Some(112))
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// "bytes 150-299/300" → 150.
fn range_start(content_range: &str) -> Option<u64> {
    content_range.trim().strip_prefix("bytes ")?.split('-').next()?.trim().parse().ok()
}

fn agent(stall: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(stall))
        .timeout_recv_response(Some(stall))
        .build()
        .into()
}

/// One GET on its own thread, so a socket that stops sending can be given up on (`stall`) and
/// cancel is noticed at once. An abandoned thread ends when its socket does.
fn request_thread(agent: ureq::Agent, url: String, from: u64, tx: SyncSender<Msg>) {
    let mut req = agent.get(&url);
    if from > 0 {
        req = req.header("Range", format!("bytes={from}-"));
    }
    let Ok(resp) = req.call() else {
        let _ = tx.send(Msg::Error);
        return;
    };
    let status = resp.status().as_u16();
    let range_start = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(range_start);
    if tx.send(Msg::Head { status, range_start }).is_err() || !matches!(status, 200 | 206) {
        return;
    }
    let mut reader = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let msg = match reader.read(&mut buf) {
            Ok(0) => Msg::End,
            Ok(n) => Msg::Data(buf[..n].to_vec()),
            Err(_) => Msg::Error,
        };
        let last = !matches!(msg, Msg::Data(_));
        if tx.send(msg).is_err() || last {
            return;
        }
    }
}

impl Downloader {
    /// Downloads, verifies and installs `items` in order. Err carries the PT-BR message
    /// (Global Constraints); cancel returns Err("cancelado") without a Failed progress.
    pub fn run(&self, items: &[Item], cancel: &AtomicBool, on_progress: &mut dyn FnMut(&Progress)) -> Result<(), String> {
        let total = items.iter().map(|i| i.size).sum();
        let p = Progress { done: 0, total, label: String::new(), phase: Phase::Downloading };
        let mut rep = Reporter { p, base: 0, last: None, sink: on_progress };
        let result = items.iter().try_for_each(|item| self.install_one(item, cancel, &mut rep));
        match result {
            Ok(()) => {
                rep.p.done = total;
                rep.phase(Phase::Done);
                Ok(())
            }
            Err(Stop::Cancel) => Err(CANCELLED.to_string()),
            Err(Stop::Fail(msg)) => {
                rep.phase(Phase::Failed(msg.clone()));
                Err(msg)
            }
        }
    }

    fn check_cancel(cancel: &AtomicBool) -> Result<(), Stop> {
        if cancel.load(Ordering::Relaxed) { Err(Stop::Cancel) } else { Ok(()) }
    }

    /// How much more space `item` needs than there is, if any.
    fn shortfall(&self, item: &Item, have: u64) -> u64 {
        let need = item.size.saturating_sub(have) + item.unpacked;
        need.saturating_sub((self.free_space)(&self.root))
    }

    fn write_error(&self, item: &Item, have: u64, path: &Path, e: io::Error) -> Stop {
        if is_disk_full(&e) {
            Stop::Fail(no_space(self.shortfall(item, have)))
        } else {
            Stop::Fail(format!("Não consegui gravar {}: {e}", path.display()))
        }
    }

    fn install_one(&self, item: &Item, cancel: &AtomicBool, rep: &mut Reporter) -> Result<(), Stop> {
        rep.p.label = item.label.clone();
        let part = self.root.join("downloads").join(format!("{}.part", item.id));
        if let Some(dir) = part.parent() {
            fs::create_dir_all(dir).map_err(|e| self.write_error(item, 0, dir, e))?;
        }
        let mut bad_hashes = 0;
        loop {
            Self::check_cancel(cancel)?;
            let short = self.shortfall(item, len_of(&part));
            if short > 0 {
                return Err(Stop::Fail(no_space(short)));
            }
            self.fetch(item, &part, cancel, rep)?;
            rep.phase(Phase::Verifying);
            let sum = sha256_file(&part).map_err(|_| Stop::Fail(corrupt(&item.label)))?;
            if sum == item.sha256 {
                break;
            }
            let _ = fs::remove_file(&part);
            bad_hashes += 1;
            if bad_hashes == 2 {
                return Err(Stop::Fail(corrupt(&item.label)));
            }
        }
        Self::check_cancel(cancel)?;
        rep.phase(Phase::Unpacking);
        self.install(item, &part)?;
        rep.base += item.size;
        rep.bytes(0);
        Ok(())
    }

    /// Fills `part` with the whole file, retrying forever while offline.
    fn fetch(&self, item: &Item, part: &Path, cancel: &AtomicBool, rep: &mut Reporter) -> Result<(), Stop> {
        loop {
            Self::check_cancel(cancel)?;
            rep.phase(Phase::Downloading);
            rep.bytes(len_of(part));
            match self.attempt(item, part, cancel, rep)? {
                Attempt::Complete => return Ok(()),
                Attempt::Restart => {
                    let _ = fs::remove_file(part);
                }
                Attempt::Offline => {
                    rep.phase(Phase::Offline);
                    let until = Instant::now() + self.retry;
                    while Instant::now() < until {
                        Self::check_cancel(cancel)?;
                        std::thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
                    }
                }
            }
        }
    }

    /// The next message from the request thread; Offline after `stall` with nothing.
    fn next(&self, rx: &mpsc::Receiver<Msg>, cancel: &AtomicBool) -> Result<Option<Msg>, Stop> {
        let since = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(msg) => return Ok(Some(msg)),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
                Err(RecvTimeoutError::Timeout) => {
                    Self::check_cancel(cancel)?;
                    if since.elapsed() >= self.stall {
                        return Ok(None);
                    }
                }
            }
        }
    }

    fn attempt(&self, item: &Item, part: &Path, cancel: &AtomicBool, rep: &mut Reporter) -> Result<Attempt, Stop> {
        let have = len_of(part);
        let (tx, rx) = mpsc::sync_channel(8);
        let (agent, url) = (agent(self.stall), item.url.clone());
        std::thread::spawn(move || request_thread(agent, url, have, tx));

        let Some(Msg::Head { status, range_start }) = self.next(&rx, cancel)? else {
            return Ok(Attempt::Offline);
        };
        let mut file = match status {
            200 => File::create(part),
            206 if range_start == Some(have) => OpenOptions::new().append(true).open(part),
            206 => return Ok(Attempt::Restart),
            416 => return Ok(Attempt::Complete),
            400..=499 => return Err(Stop::Fail(SITE_CHANGED.to_string())),
            _ => return Ok(Attempt::Offline),
        }
        .map_err(|e| self.write_error(item, have, part, e))?;
        let mut written = if status == 200 { 0 } else { have };
        loop {
            match self.next(&rx, cancel)? {
                Some(Msg::Data(bytes)) => {
                    file.write_all(&bytes).map_err(|e| self.write_error(item, written, part, e))?;
                    written += bytes.len() as u64;
                    rep.bytes(written);
                }
                Some(Msg::End) => {
                    file.flush().map_err(|e| self.write_error(item, written, part, e))?;
                    return Ok(Attempt::Complete);
                }
                _ => return Ok(Attempt::Offline),
            }
        }
    }

    /// Moves a verified download into place.
    fn install(&self, item: &Item, part: &Path) -> Result<(), Stop> {
        match &item.unpack {
            Unpack::File { to } => {
                let dest = self.root.join(to);
                if let Some(dir) = dest.parent() {
                    fs::create_dir_all(dir).map_err(|e| self.write_error(item, item.size, dir, e))?;
                }
                fs::rename(part, &dest).map_err(|e| self.write_error(item, item.size, &dest, e))
            }
            Unpack::Zip { dir, only, to } => {
                let files = self.unzip(item, part, dir, only, to)?;
                if !item.expect.iter().all(|rel| files.iter().any(|(f, _)| f == rel)) {
                    return Err(Stop::Fail(SITE_CHANGED.to_string()));
                }
                record_installed(&self.root, &item.id, &files).map_err(|e| Stop::Fail(e.to_string()))?;
                let _ = fs::remove_file(part);
                Ok(())
            }
        }
    }

    /// Writes the wanted entries of `dir` flat into `to`; returns (path relative to root, size).
    fn unzip(&self, item: &Item, part: &Path, dir: &str, only: &[String], to: &str) -> Result<Vec<(String, u64)>, Stop> {
        let bad = |_| Stop::Fail(corrupt(&item.label));
        let mut zip = zip::ZipArchive::new(File::open(part).map_err(bad)?).map_err(|_| Stop::Fail(corrupt(&item.label)))?;
        let out_dir = self.root.join(to);
        fs::create_dir_all(&out_dir).map_err(|e| self.write_error(item, item.size, &out_dir, e))?;
        let prefix = format!("{dir}/");
        let mut files = Vec::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|_| Stop::Fail(corrupt(&item.label)))?;
            let name = entry.name().map_err(|_| Stop::Fail(corrupt(&item.label)))?.to_string();
            let Some(file) = name.strip_prefix(&prefix) else { continue };
            let wanted = if only.is_empty() { file.to_ascii_lowercase().ends_with(".dll") } else { only.iter().any(|o| o == file) };
            if file.is_empty() || file.contains('/') || !wanted {
                continue;
            }
            let dest = out_dir.join(file);
            let tmp = out_dir.join(format!("{file}.tmp"));
            let written = File::create(&tmp)
                .and_then(|mut out| io::copy(&mut entry, &mut out))
                .and_then(|n| fs::rename(&tmp, &dest).map(|()| n))
                .map_err(|e| {
                    let _ = fs::remove_file(&tmp);
                    self.write_error(item, item.size, &dest, e)
                })?;
            files.push((format!("{to}/{file}"), written));
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::manifest::{missing, Item, Unpack};
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Clone, Copy)]
    enum Mode {
        Normal,
        /// The first request sends only this many bytes, then the connection drops.
        DropFirstAfter(usize),
        /// Always answers 200 with the whole body.
        IgnoreRange,
        Status(u16),
        /// The body with one byte changed (so the hash never matches).
        WrongBytes,
        /// `/start` answers 302 to `/file`, which behaves like `Normal`.
        Redirect,
        /// The first request sends this many bytes, then keeps the socket open and silent.
        StallFirstAfter(usize),
    }

    struct Server {
        url: String,
        /// The `Range` header of every request for the file, in order.
        ranges: Arc<Mutex<Vec<Option<String>>>>,
    }

    fn read_head(stream: &mut std::net::TcpStream) -> String {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                break;
            }
            head.push(byte[0]);
        }
        String::from_utf8_lossy(&head).into_owned()
    }

    fn serve(body: Vec<u8>, mode: Mode) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let log = ranges.clone();
        std::thread::spawn(move || {
            let mut served = 0;
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let head = read_head(&mut stream);
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let range = head
                    .lines()
                    .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("range")).map(|(_, v)| v.trim().to_string()));
                if matches!(mode, Mode::Redirect) && path == "/start" {
                    let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                log.lock().unwrap().push(range.clone());
                served += 1;
                let start = range
                    .as_deref()
                    .and_then(|r| r.strip_prefix("bytes="))
                    .and_then(|r| r.strip_suffix('-'))
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut data = body.clone();
                if matches!(mode, Mode::WrongBytes) {
                    data[0] ^= 0xFF;
                }
                let (status, slice) = match mode {
                    Mode::Status(code) => (format!("{code} Nope"), Vec::new()),
                    Mode::IgnoreRange => ("200 OK".to_string(), data),
                    _ if start == 0 => ("200 OK".to_string(), data),
                    _ if start >= data.len() => ("416 Range Not Satisfiable".to_string(), Vec::new()),
                    _ => ("206 Partial Content".to_string(), data[start..].to_vec()),
                };
                let content_range = if status.starts_with("206") {
                    format!("Content-Range: bytes {start}-{}/{}\r\n", body.len() - 1, body.len())
                } else {
                    String::new()
                };
                let header = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n{content_range}Connection: close\r\n\r\n", slice.len());
                let _ = stream.write_all(header.as_bytes());
                let sent = match mode {
                    Mode::DropFirstAfter(n) | Mode::StallFirstAfter(n) if served == 1 => &slice[..n.min(slice.len())],
                    _ => &slice[..],
                };
                let _ = stream.write_all(sent);
                let _ = stream.flush();
                if matches!(mode, Mode::StallFirstAfter(_)) && served == 1 {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(3));
                        drop(stream);
                    });
                }
            }
        });
        let path = if matches!(mode, Mode::Redirect) { "start" } else { "file" };
        Server { url: format!("http://{addr}/{path}"), ranges }
    }

    fn body() -> Vec<u8> {
        (0..300_000u32).map(|i| (i * 31 % 251) as u8).collect()
    }

    fn hex_sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn file_item(url: &str, body: &[u8]) -> Item {
        Item {
            id: "model".into(),
            label: "Modelo".into(),
            url: url.into(),
            size: body.len() as u64,
            sha256: hex_sha256(body),
            unpacked: body.len() as u64,
            unpack: Unpack::File { to: "models/m.bin".into() },
            expect: vec!["models/m.bin".into()],
        }
    }

    fn downloader(root: &Path) -> Downloader {
        Downloader {
            root: root.to_path_buf(),
            retry: Duration::from_millis(10),
            stall: Duration::from_secs(5),
            free_space: Box::new(|_| u64::MAX),
        }
    }

    fn run(d: &Downloader, items: &[Item]) -> (Result<(), String>, Vec<Progress>) {
        let mut seen = Vec::new();
        let result = d.run(items, &AtomicBool::new(false), &mut |p| seen.push(p.clone()));
        (result, seen)
    }

    fn part(root: &Path, id: &str) -> std::path::PathBuf {
        root.join("downloads").join(format!("{id}.part"))
    }

    fn put_part(root: &Path, id: &str, bytes: &[u8]) {
        std::fs::create_dir_all(root.join("downloads")).unwrap();
        std::fs::write(part(root, id), bytes).unwrap();
    }

    #[test]
    fn downloads_and_verifies_a_file() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::Normal);
        let (result, seen) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        assert_eq!(std::fs::read(d.path().join("models/m.bin")).unwrap(), body);
        assert!(!part(d.path(), "model").exists());
        let last = seen.last().unwrap();
        assert_eq!(last.phase, Phase::Done);
        assert_eq!((last.done, last.total), (body.len() as u64, body.len() as u64));
    }

    #[test]
    fn resumes_from_the_part_file() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let half = body.len() / 2;
        put_part(d.path(), "model", &body[..half]);
        let server = serve(body.clone(), Mode::Normal);
        let (result, _) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        assert_eq!(*server.ranges.lock().unwrap(), [Some(format!("bytes={half}-"))]);
        assert_eq!(std::fs::read(d.path().join("models/m.bin")).unwrap(), body);
    }

    #[test]
    fn resume_survives_a_redirect() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let half = body.len() / 2;
        put_part(d.path(), "model", &body[..half]);
        let server = serve(body.clone(), Mode::Redirect);
        let (result, _) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        assert_eq!(*server.ranges.lock().unwrap(), [Some(format!("bytes={half}-"))]);
        assert_eq!(std::fs::read(d.path().join("models/m.bin")).unwrap(), body);
    }

    #[test]
    fn connection_drop_resumes_after_retry() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::DropFirstAfter(1000));
        let (result, seen) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        assert!(seen.iter().any(|p| p.phase == Phase::Offline));
        assert_eq!(server.ranges.lock().unwrap()[1], Some("bytes=1000-".to_string()));
        assert_eq!(std::fs::read(d.path().join("models/m.bin")).unwrap(), body);
    }

    #[test]
    fn silent_server_counts_as_offline_and_resumes() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::StallFirstAfter(1000));
        let mut dl = downloader(d.path());
        dl.stall = Duration::from_millis(300);
        let started = std::time::Instant::now();
        let (result, seen) = run(&dl, &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        assert!(seen.iter().any(|p| p.phase == Phase::Offline));
        assert_eq!(server.ranges.lock().unwrap()[1], Some("bytes=1000-".to_string()));
        assert_eq!(std::fs::read(d.path().join("models/m.bin")).unwrap(), body);
    }

    #[test]
    fn server_ignoring_range_restarts_cleanly() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        put_part(d.path(), "model", &body[..body.len() / 2]);
        let server = serve(body.clone(), Mode::IgnoreRange);
        let (result, _) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Ok(()));
        let got = std::fs::read(d.path().join("models/m.bin")).unwrap();
        assert_eq!(got.len(), body.len());
        assert_eq!(got, body);
    }

    #[test]
    fn wrong_hash_retries_once_then_fails() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::WrongBytes);
        let (result, seen) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        let msg = "O arquivo Modelo veio corrompido. Tente de novo mais tarde.";
        assert_eq!(result, Err(msg.to_string()));
        assert_eq!(*server.ranges.lock().unwrap(), [None, None]);
        assert!(!part(d.path(), "model").exists());
        assert!(!d.path().join("models/m.bin").exists());
        assert_eq!(seen.last().unwrap().phase, Phase::Failed(msg.to_string()));
    }

    #[test]
    fn missing_file_says_the_site_changed() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::Status(404));
        let (result, _) = run(&downloader(d.path()), &[file_item(&server.url, &body)]);
        assert_eq!(result, Err("Um dos sites de download mudou. Avise quem te mandou o programa.".to_string()));
    }

    #[test]
    fn not_enough_space_stops_before_downloading() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::Normal);
        let mut item = file_item(&server.url, &body);
        item.unpacked = 2 * GIB;
        let mut dl = downloader(d.path());
        dl.free_space = Box::new(|_| 1 << 20);
        let (result, _) = run(&dl, &[item]);
        let err = result.unwrap_err();
        assert!(err.starts_with("Falta espaço no disco: libere "), "{err}");
        assert_eq!(err, "Falta espaço no disco: libere 2 GB e tente de novo.");
        assert!(server.ranges.lock().unwrap().is_empty());
    }

    fn wheel_bytes() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, len) in [("nvidia/cudnn/bin/a.dll", 1000), ("nvidia/cudnn/bin/b.dll", 2500), ("nvidia/cudnn/include/x.h", 10)] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(&vec![7u8; len]).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_item_extracts_only_the_listed_dlls_and_deletes_the_wheel() {
        let (d, wheel) = (tempfile::tempdir().unwrap(), wheel_bytes());
        let server = serve(wheel.clone(), Mode::Normal);
        let item = Item {
            id: "cudnn".into(),
            label: "cuDNN (NVIDIA)".into(),
            url: server.url.clone(),
            size: wheel.len() as u64,
            sha256: hex_sha256(&wheel),
            unpacked: 3500,
            unpack: Unpack::Zip { dir: "nvidia/cudnn/bin".into(), only: vec![], to: "runtime".into() },
            expect: vec!["runtime/a.dll".into(), "runtime/b.dll".into()],
        };
        let (result, _) = run(&downloader(d.path()), &[item.clone()]);
        assert_eq!(result, Ok(()));
        assert_eq!(std::fs::metadata(d.path().join("runtime/a.dll")).unwrap().len(), 1000);
        assert_eq!(std::fs::metadata(d.path().join("runtime/b.dll")).unwrap().len(), 2500);
        assert!(!d.path().join("runtime/x.h").exists());
        assert!(!part(d.path(), "cudnn").exists());
        let record: BTreeMap<String, BTreeMap<String, u64>> =
            toml::from_str(&std::fs::read_to_string(d.path().join("installed.toml")).unwrap()).unwrap();
        assert_eq!(record["cudnn"]["runtime/a.dll"], 1000);
        assert_eq!(record["cudnn"]["runtime/b.dll"], 2500);
        assert!(missing(d.path(), &[item]).is_empty());
    }

    #[test]
    fn cancel_stops_quietly() {
        let (d, body) = (tempfile::tempdir().unwrap(), body());
        let server = serve(body.clone(), Mode::Normal);
        let mut seen = Vec::new();
        let result = downloader(d.path()).run(&[file_item(&server.url, &body)], &AtomicBool::new(true), &mut |p| seen.push(p.clone()));
        assert_eq!(result, Err("cancelado".to_string()));
        assert!(!seen.iter().any(|p| matches!(p.phase, Phase::Failed(_))));
    }

    /// Content-Length of `url` after redirects, from a HEAD request.
    fn head_length(url: &str) -> Result<u64, String> {
        let resp = agent(Duration::from_secs(30)).head(url).call().map_err(|e| e.to_string())?;
        if resp.status().as_u16() != 200 {
            return Err(format!("HTTP {}", resp.status()));
        }
        resp.headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| "no Content-Length".to_string())
    }

    /// Opt-in (RRT_ONLINE=1): every pinned URL still answers with the pinned size.
    #[test]
    fn manifest_sources_answer() {
        if std::env::var("RRT_ONLINE").as_deref() != Ok("1") {
            println!("skipped (set RRT_ONLINE=1)");
            return;
        }
        // Both installers' lists (the shared models are asked twice: cheap, HEAD only).
        use crate::gpu::Gpu;
        use crate::setup::manifest::items_for;
        for item in items_for(Gpu::Nvidia).into_iter().chain(items_for(Gpu::Amd)) {
            let len = head_length(&item.url).unwrap_or_else(|e| panic!("{}: {e}", item.id));
            assert_eq!(len, item.size, "{}", item.id);
            println!("OK {} {}", item.id, len);
        }
    }
}
