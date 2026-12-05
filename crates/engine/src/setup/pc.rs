//! "Seu PC aguenta?": the NVIDIA card and driver (read through nvml.dll, which ships with the
//! driver) and the free disk space. Only reads; the verdict itself is pure.

use std::path::Path;

use serde::Serialize;

use super::manifest::GIB;

const MIN_DRIVER: u32 = 528;
/// whisper.cpp is built for 7.5, 8.6, 8.9 and 12.0.
const MIN_COMPUTE: (u32, u32) = (7, 5);
const SMALL_VRAM_MB: u64 = 6000;
const NO_NVIDIA: &str = "Por enquanto o tradutor só funciona com placas NVIDIA. Suporte a AMD está nos planos.";

#[derive(Debug, Clone, PartialEq)]
pub struct GpuInfo {
    pub name: String,
    pub vram_mb: u64,
    pub compute: (u32, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NvidiaInfo {
    pub driver: String,
    pub gpus: Vec<GpuInfo>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Ok,
    Warn,
    Block,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
pub enum Link {
    NvidiaDrivers,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CheckLine {
    pub level: Level,
    pub text: String,
    pub link: Option<Link>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PcReport {
    pub lines: Vec<CheckLine>,
    pub blocked: bool,
}

fn line(level: Level, text: String) -> CheckLine {
    CheckLine { level, text, link: None }
}

/// GiB, as Windows shows "GB".
fn gb_down(bytes: u64) -> u64 {
    bytes / GIB
}
fn gb_up(bytes: u64) -> u64 {
    bytes.div_ceil(GIB)
}

/// The verdict of the first screen. `required` = free space the missing downloads need
/// (`manifest::required_free`; 0 = nothing to download).
pub fn check_pc(nvidia: &Result<NvidiaInfo, String>, free: u64, required: u64) -> PcReport {
    let Ok(info) = nvidia else {
        return PcReport { lines: vec![line(Level::Block, NO_NVIDIA.into())], blocked: true };
    };
    let mut lines = Vec::new();
    let usable = info.gpus.iter().filter(|g| g.compute >= MIN_COMPUTE).max_by_key(|g| g.vram_mb);
    match usable {
        Some(gpu) => {
            let gb = (gpu.vram_mb + 512) / 1024;
            lines.push(if gpu.vram_mb < SMALL_VRAM_MB {
                line(Level::Warn, format!("Placa {} · {gb} GB (o jogo pode ficar mais pesado)", gpu.name))
            } else {
                line(Level::Ok, format!("Placa {} · {gb} GB", gpu.name))
            });
        }
        None => {
            let name = info.gpus.iter().max_by_key(|g| g.vram_mb).map(|g| g.name.as_str()).unwrap_or("NVIDIA");
            lines.push(line(
                Level::Block,
                format!("A placa {name} é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova."),
            ));
        }
    }
    let major: u32 = info.driver.split('.').next().and_then(|m| m.trim().parse().ok()).unwrap_or(0);
    lines.push(if major >= MIN_DRIVER {
        line(Level::Ok, format!("Driver {} (precisa de {MIN_DRIVER} ou mais novo)", info.driver))
    } else {
        CheckLine {
            level: Level::Block,
            text: format!("Driver {}: atualize o driver da NVIDIA (precisa do {MIN_DRIVER} ou mais novo).", info.driver),
            link: Some(Link::NvidiaDrivers),
        }
    });
    lines.push(if required == 0 {
        line(Level::Ok, "Arquivos já baixados".into())
    } else if free >= required {
        line(Level::Ok, format!("Espaço livre: {} GB (precisa de {} GB)", gb_down(free), gb_up(required)))
    } else {
        line(
            Level::Block,
            format!("Espaço livre: {} GB. Libere mais {} GB para baixar os arquivos.", gb_down(free), gb_up(required - free)),
        )
    });
    let blocked = lines.iter().any(|l| l.level == Level::Block);
    PcReport { lines, blocked }
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type Device = *mut std::ffi::c_void;

/// Card, memory and driver of every NVIDIA GPU. Err = no usable NVIDIA driver here.
pub fn query_nvidia() -> Result<NvidiaInfo, String> {
    use std::ffi::{CStr, c_char, c_int, c_uint};

    use libloading::{Library, Symbol};

    const NVSMI: &str = r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll";
    // SAFETY: nvml.dll is NVIDIA's management library; the symbols below have the signatures of
    // its public header (nvml.h), and every buffer passed is as large as the length given.
    unsafe {
        let lib = Library::new("nvml.dll")
            .or_else(|_| Library::new(NVSMI))
            .map_err(|e| format!("nvml.dll: {e}"))?;
        let sym = |name: &[u8]| -> Result<Symbol<'_, *const ()>, String> {
            lib.get(name).map_err(|e| format!("nvml {}: {e}", String::from_utf8_lossy(name)))
        };
        let init: Symbol<unsafe extern "C" fn() -> c_int> = std::mem::transmute(sym(b"nvmlInit_v2\0")?);
        let shutdown: Symbol<unsafe extern "C" fn() -> c_int> = std::mem::transmute(sym(b"nvmlShutdown\0")?);
        let driver_version: Symbol<unsafe extern "C" fn(*mut c_char, c_uint) -> c_int> =
            std::mem::transmute(sym(b"nvmlSystemGetDriverVersion\0")?);
        let count: Symbol<unsafe extern "C" fn(*mut c_uint) -> c_int> = std::mem::transmute(sym(b"nvmlDeviceGetCount_v2\0")?);
        let by_index: Symbol<unsafe extern "C" fn(c_uint, *mut Device) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetHandleByIndex_v2\0")?);
        let name: Symbol<unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetName\0")?);
        let memory: Symbol<unsafe extern "C" fn(Device, *mut NvmlMemory) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetMemoryInfo\0")?);
        let compute: Symbol<unsafe extern "C" fn(Device, *mut c_int, *mut c_int) -> c_int> =
            std::mem::transmute(sym(b"nvmlDeviceGetCudaComputeCapability\0")?);

        if init() != 0 {
            return Err("nvmlInit falhou".into());
        }
        let result = (|| {
            let mut buf = [0 as c_char; 96];
            if driver_version(buf.as_mut_ptr(), buf.len() as c_uint) != 0 {
                return Err("versão do driver".to_string());
            }
            let driver = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
            let mut n: c_uint = 0;
            if count(&mut n) != 0 || n == 0 {
                return Err("nenhuma placa NVIDIA".to_string());
            }
            let mut gpus = Vec::new();
            for i in 0..n {
                let mut dev: Device = std::ptr::null_mut();
                if by_index(i, &mut dev) != 0 {
                    continue;
                }
                let mut buf = [0 as c_char; 96];
                let gpu_name = if name(dev, buf.as_mut_ptr(), buf.len() as c_uint) == 0 {
                    CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
                } else {
                    "NVIDIA".to_string()
                };
                let mut mem = NvmlMemory::default();
                let vram_mb = if memory(dev, &mut mem) == 0 { mem.total / (1024 * 1024) } else { 0 };
                let (mut major, mut minor) = (0, 0);
                let cc = if compute(dev, &mut major, &mut minor) == 0 { (major as u32, minor as u32) } else { (0, 0) };
                gpus.push(GpuInfo { name: gpu_name, vram_mb, compute: cc });
            }
            if gpus.is_empty() {
                return Err("nenhuma placa NVIDIA".to_string());
            }
            Ok(NvidiaInfo { driver, gpus })
        })();
        shutdown();
        result
    }
}

/// Bytes free for this user on the disk of `path` (or of its nearest existing parent); 0 if unknown.
pub fn free_space(path: &Path) -> u64 {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;

    let Some(existing) = path.ancestors().find(|p| p.exists()) else { return 0 };
    let mut avail = 0u64;
    // SAFETY: a valid path string and an out pointer to a local.
    match unsafe { GetDiskFreeSpaceExW(&HSTRING::from(existing.as_os_str()), Some(&mut avail), None, None) } {
        Ok(()) => avail,
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtx(name: &str, vram_mb: u64, compute: (u32, u32)) -> GpuInfo {
        GpuInfo { name: format!("NVIDIA GeForce {name}"), vram_mb, compute }
    }

    fn pc(driver: &str, gpus: Vec<GpuInfo>) -> Result<NvidiaInfo, String> {
        Ok(NvidiaInfo { driver: driver.into(), gpus })
    }

    fn texts(r: &PcReport) -> Vec<&str> {
        r.lines.iter().map(|l| l.text.as_str()).collect()
    }

    const FREE: u64 = 80 * GIB;
    const NEED: u64 = 6 * GIB;

    #[test]
    fn no_nvidia_blocks_with_the_amd_message() {
        let r = check_pc(&Err("nvml.dll não encontrado".into()), FREE, NEED);
        assert_eq!(r.lines, [CheckLine { level: Level::Block, text: NO_NVIDIA.into(), link: None }]);
        assert!(r.blocked);
    }

    #[test]
    fn healthy_pc_passes() {
        let r = check_pc(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED);
        assert_eq!(
            texts(&r),
            ["Placa NVIDIA GeForce RTX 3060 · 12 GB", "Driver 566.36 (precisa de 528 ou mais novo)", "Espaço livre: 80 GB (precisa de 6 GB)"]
        );
        assert!(r.lines.iter().all(|l| l.level == Level::Ok));
        assert!(!r.blocked);
    }

    #[test]
    fn old_driver_blocks() {
        let r = check_pc(&pc("527.56", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED);
        let line = &r.lines[1];
        assert_eq!(line.text, "Driver 527.56: atualize o driver da NVIDIA (precisa do 528 ou mais novo).");
        assert_eq!((line.level, line.link), (Level::Block, Some(Link::NvidiaDrivers)));
        assert!(r.blocked);
        assert!(!check_pc(&pc("528.02", vec![rtx("RTX 3060", 12288, (8, 6))]), FREE, NEED).blocked);
    }

    #[test]
    fn pre_turing_card_blocks() {
        let r = check_pc(&pc("566.36", vec![rtx("GTX 1080", 8192, (6, 1))]), FREE, NEED);
        assert_eq!(
            (r.lines[0].level, r.lines[0].text.as_str()),
            (Level::Block, "A placa NVIDIA GeForce GTX 1080 é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova.")
        );
        assert!(r.blocked);
    }

    #[test]
    fn small_vram_only_warns() {
        let r = check_pc(&pc("566.36", vec![rtx("RTX 3050", 4096, (8, 6))]), FREE, NEED);
        assert_eq!(
            (r.lines[0].level, r.lines[0].text.as_str()),
            (Level::Warn, "Placa NVIDIA GeForce RTX 3050 · 4 GB (o jogo pode ficar mais pesado)")
        );
        assert!(!r.blocked);
    }

    #[test]
    fn low_disk_blocks_with_how_much_to_free() {
        let (free, need) = (GIB * 7 / 2, GIB * 27 / 5); // 3.5 GiB free, 5.4 GiB needed
        let r = check_pc(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), free, need);
        assert_eq!(
            (r.lines[2].level, r.lines[2].text.as_str()),
            (Level::Block, "Espaço livre: 3 GB. Libere mais 2 GB para baixar os arquivos.")
        );
        assert!(r.blocked);
    }

    #[test]
    fn nothing_to_download_needs_no_space() {
        let r = check_pc(&pc("566.36", vec![rtx("RTX 3060", 12288, (8, 6))]), GIB / 2, 0);
        assert_eq!((r.lines[2].level, r.lines[2].text.as_str()), (Level::Ok, "Arquivos já baixados"));
    }

    #[test]
    fn picks_the_best_card() {
        let r = check_pc(&pc("566.36", vec![rtx("GTX 1080", 8192, (6, 1)), rtx("RTX 2060", 6144, (7, 5))]), FREE, NEED);
        assert_eq!(r.lines[0].text, "Placa NVIDIA GeForce RTX 2060 · 6 GB");
        assert!(!r.blocked);
    }

    #[test]
    fn free_space_of_a_missing_folder_uses_its_parent() {
        let d = tempfile::tempdir().unwrap();
        assert!(free_space(&d.path().join("not/yet/here")) > 0);
    }

    #[test]
    #[ignore]
    fn nvml_sees_this_pc() {
        let info = query_nvidia().unwrap();
        println!("{info:?}");
        assert!(!info.gpus.is_empty());
    }
}
