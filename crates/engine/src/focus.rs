//! Is the game the foreground window? Read-only: never opens a handle to the game process.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// What is in the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Foreground {
    Game,
    /// This app's own window.
    App,
    Other,
    None,
}

/// "Keys only with the game focused" and the game's executable; the settings change them
/// while running.
#[derive(Debug)]
pub struct FocusRule {
    only_when_focused: AtomicBool,
    /// Lowercase.
    process: Mutex<String>,
    generation: AtomicU64,
}

impl FocusRule {
    pub fn new(only_when_focused: bool, process: &str) -> FocusRule {
        FocusRule {
            only_when_focused: AtomicBool::new(only_when_focused),
            process: Mutex::new(process.to_lowercase()),
            generation: AtomicU64::new(0),
        }
    }

    pub fn set(&self, only_when_focused: bool, process: &str) {
        *self.process.lock().unwrap_or_else(|e| e.into_inner()) = process.to_lowercase();
        self.only_when_focused.store(only_when_focused, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn only_when_focused(&self) -> bool {
        self.only_when_focused.load(Ordering::SeqCst)
    }

    /// Whether keys (and the status window) may act with `fg` in front.
    pub fn allows(&self, fg: Foreground) -> bool {
        fg == Foreground::Game || !self.only_when_focused()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn process(&self) -> String {
        self.process.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub struct FocusWatcher {
    rule: Arc<FocusRule>,
    last_pid: u32,
    last_generation: u64,
    last_result: Foreground,
}

impl FocusWatcher {
    pub fn new(rule: Arc<FocusRule>) -> Self {
        Self { rule, last_pid: 0, last_generation: u64::MAX, last_result: Foreground::None }
    }

    /// Looks up the process name only when the foreground process or the rule changed.
    pub fn foreground(&mut self) -> Foreground {
        let Some(pid) = foreground_pid() else {
            self.last_pid = 0;
            return Foreground::None;
        };
        let generation = self.rule.generation();
        if pid != self.last_pid || generation != self.last_generation {
            self.last_pid = pid;
            self.last_generation = generation;
            self.last_result = if pid == std::process::id() {
                Foreground::App
            } else if process_name_of(pid).is_some_and(|name| name.to_lowercase() == self.rule.process()) {
                Foreground::Game
            } else {
                Foreground::Other
            };
        }
        self.last_result
    }

    pub fn game_focused(&mut self) -> bool {
        self.foreground() == Foreground::Game
    }

    pub fn rule(&self) -> &FocusRule {
        &self.rule
    }
}

fn foreground_pid() -> Option<u32> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Executable name of `pid` from a Toolhelp snapshot (no OpenProcess on the target).
fn process_name_of(pid: u32) -> Option<String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            if entry.th32ProcessID == pid {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                found = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
                break;
            }
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a desktop"]
    fn focused_process_is_not_some_random_name() {
        let rule = Arc::new(FocusRule::new(true, "definitely-not-running-xyz.exe"));
        assert!(!FocusWatcher::new(rule).game_focused());
    }

    #[test]
    fn focus_rule_allows_any_window_when_not_limited() {
        let rule = FocusRule::new(true, "ROB RUN.exe");
        assert!(rule.allows(Foreground::Game));
        assert!(!rule.allows(Foreground::Other));
        assert!(!rule.allows(Foreground::None));
        rule.set(false, "ROB RUN.exe");
        assert!(rule.allows(Foreground::Other));
        assert!(!rule.only_when_focused());
    }

    #[test]
    fn rule_change_bumps_the_generation() {
        let rule = FocusRule::new(true, "ROB RUN.exe");
        let before = rule.generation();
        rule.set(true, "Outro.exe");
        assert_ne!(rule.generation(), before);
        assert_eq!(rule.process(), "outro.exe");
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn current_process_name_is_found() {
        let name = process_name_of(std::process::id()).expect("own process in snapshot");
        assert!(name.to_lowercase().ends_with(".exe"), "{name}");
    }
}
