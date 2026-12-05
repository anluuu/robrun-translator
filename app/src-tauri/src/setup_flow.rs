//! First-run rules that decide where sound may go. Pure, so they are tested on their own.

use rrt_engine::focus::Foreground;
use rrt_engine::output::Route;

/// What the app does when it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    /// Everything is in place: load the models as before.
    Engine,
    /// The first-run screens were never finished.
    FirstRun,
    /// Finished before, but some downloaded file is gone: download it again, then load.
    Repair,
}

pub fn startup(setup_done: bool, missing: usize) -> Startup {
    match (setup_done, missing) {
        (false, _) => Startup::FirstRun,
        (true, 0) => Startup::Engine,
        (true, _) => Startup::Repair,
    }
}

/// What a press of T does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkMode {
    Translate(Route),
    Live,
}

/// T counts when the focus rule allows it, or, during the final test, with this app focused.
pub fn talk_allowed(rule_allows: bool, fg: Foreground, test_armed: bool) -> bool {
    rule_allows || (test_armed && fg == Foreground::App)
}

/// The final test always translates and plays only on the headset (never live voice, never the
/// CABLE), whatever the translation switch says.
pub fn talk_mode(test_armed: bool, translation_on: bool) -> TalkMode {
    if test_armed {
        TalkMode::Translate(Route::HeadsetOnly)
    } else if translation_on { TalkMode::Translate(Route::Game) } else { TalkMode::Live }
}

/// Soundboard and other taps are ignored while the final test is armed: they would reach the game.
pub fn tap_allowed(test_armed: bool) -> bool {
    !test_armed
}

/// The virtual cable: never a headset, never where a test beep goes.
pub fn is_cable(device: &str) -> bool {
    device.to_uppercase().contains("CABLE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_until_done() {
        assert_eq!(startup(false, 0), Startup::FirstRun);
        assert_eq!(startup(false, 3), Startup::FirstRun);
    }

    #[test]
    fn repair_when_files_are_missing() {
        assert_eq!(startup(true, 2), Startup::Repair);
        assert_eq!(startup(true, 0), Startup::Engine);
    }

    #[test]
    fn armed_test_never_goes_live_or_to_the_game() {
        assert_eq!(talk_mode(true, false), TalkMode::Translate(Route::HeadsetOnly));
        assert_eq!(talk_mode(true, true), TalkMode::Translate(Route::HeadsetOnly));
        assert_eq!(talk_mode(false, true), TalkMode::Translate(Route::Game));
        assert_eq!(talk_mode(false, false), TalkMode::Live);
    }

    #[test]
    fn armed_test_works_with_the_app_focused() {
        assert!(talk_allowed(false, Foreground::App, true));
        assert!(!talk_allowed(false, Foreground::App, false));
        assert!(!talk_allowed(false, Foreground::Other, true));
        assert!(talk_allowed(true, Foreground::Game, false));
    }

    #[test]
    fn taps_are_ignored_while_the_test_is_armed() {
        assert!(!tap_allowed(true));
        assert!(tap_allowed(false));
    }

    #[test]
    fn test_beep_refuses_the_cable() {
        assert!(is_cable("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_cable("cable input"));
        assert!(!is_cable("Fones de ouvido (HyperX Cloud II)"));
    }
}
