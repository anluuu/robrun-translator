//! The only things the app ever opens outside itself: a fixed list, never a URL from elsewhere.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    VbCable,
    NvidiaDrivers,
    SoundSettings,
    AmdDrivers,
    /// The project's GitHub Releases, where both installers are.
    Releases,
}

impl LinkTarget {
    pub fn target(self) -> &'static str {
        match self {
            LinkTarget::VbCable => "https://vb-audio.com/Cable/",
            LinkTarget::NvidiaDrivers => "https://www.nvidia.com/pt-br/drivers/",
            LinkTarget::SoundSettings => "ms-settings:sound",
            LinkTarget::AmdDrivers => "https://www.amd.com/en/support/download/drivers.html",
            LinkTarget::Releases => "https://github.com/anluuu/robrun-translator/releases",
        }
    }
}

/// Opens the target in the default browser (or the Windows settings page).
pub fn open(link: LinkTarget) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};

    let target = HSTRING::from(link.target());
    // SAFETY: both strings outlive the call; no window handle is passed.
    let result = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
    // ShellExecuteW reports success with a value above 32.
    if result.0 as isize > 32 { Ok(()) } else { Err(format!("Não consegui abrir {}.", link.target())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_the_fixed_ones() {
        assert_eq!(LinkTarget::VbCable.target(), "https://vb-audio.com/Cable/");
        assert_eq!(LinkTarget::NvidiaDrivers.target(), "https://www.nvidia.com/pt-br/drivers/");
        assert_eq!(LinkTarget::SoundSettings.target(), "ms-settings:sound");
        assert_eq!(LinkTarget::Releases.target(), "https://github.com/anluuu/robrun-translator/releases");
        assert_eq!(LinkTarget::AmdDrivers.target(), "https://www.amd.com/en/support/download/drivers.html");
    }

    #[test]
    fn the_window_names_them_like_the_pc_check() {
        let from_ui: LinkTarget = serde_json::from_str("\"NvidiaDrivers\"").unwrap();
        assert_eq!(from_ui, LinkTarget::NvidiaDrivers);
        assert_eq!(serde_json::to_string(&super::super::pc::Link::NvidiaDrivers).unwrap(), "\"NvidiaDrivers\"");
        for (link, name) in [(super::super::pc::Link::Releases, "\"Releases\""), (super::super::pc::Link::AmdDrivers, "\"AmdDrivers\"")] {
            assert_eq!(serde_json::to_string(&link).unwrap(), name);
            assert!(serde_json::from_str::<LinkTarget>(name).is_ok());
        }
        assert!(serde_json::from_str::<LinkTarget>("\"https://example.com\"").is_err());
    }
}
