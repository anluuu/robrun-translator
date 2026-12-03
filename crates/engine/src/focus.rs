//! Is the game the foreground window? Read-only: never opens a handle to the game process.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

pub struct FocusWatcher {
    process_name: String,
    last_pid: u32,
    last_result: bool,
}

impl FocusWatcher {
    pub fn new(process_name: &str) -> Self {
        Self { process_name: process_name.to_lowercase(), last_pid: 0, last_result: false }
    }

    /// Looks up the process name only when the foreground process changed.
    pub fn game_focused(&mut self) -> bool {
        let Some(pid) = foreground_pid() else {
            self.last_pid = 0;
            return false;
        };
        if pid != self.last_pid {
            self.last_pid = pid;
            self.last_result =
                process_name_of(pid).is_some_and(|name| name.to_lowercase() == self.process_name);
        }
        self.last_result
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
        assert!(!FocusWatcher::new("definitely-not-running-xyz.exe").game_focused());
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn current_process_name_is_found() {
        let name = process_name_of(std::process::id()).expect("own process in snapshot");
        assert!(name.to_lowercase().ends_with(".exe"), "{name}");
    }
}
