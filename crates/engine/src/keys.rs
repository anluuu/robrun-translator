//! Talk key: read-only polling of the key state (never sends or suppresses input).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// A Windows virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key(pub i32);

impl Key {
    /// `A`–`Z`, `F1`–`F12`, `Num0`–`Num9` (case-insensitive).
    pub fn parse(name: &str) -> Option<Key> {
        let upper = name.trim().to_ascii_uppercase();
        let b = upper.as_bytes();
        if b.len() == 1 && b[0].is_ascii_uppercase() {
            return Some(Key(b[0] as i32)); // VK_A..VK_Z equal ASCII
        }
        if let Some(n) = upper.strip_prefix("NUM").and_then(|d| d.parse::<i32>().ok()) {
            return (0..=9).contains(&n).then_some(Key(0x60 + n)); // VK_NUMPAD0..9
        }
        if let Some(n) = upper.strip_prefix('F').and_then(|d| d.parse::<i32>().ok()) {
            return (1..=12).contains(&n).then_some(Key(0x70 + n - 1)); // VK_F1..F12
        }
        None
    }
}

/// The soundboard's keys, in the order sounds get them.
pub const SOUND_KEYS: [&str; 9] = ["Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9"];

/// What a tapped key does (besides the talk key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Profile,
    StopSound,
    /// Index into the soundboard.
    Sound(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct ActionKeys {
    pub profile: Key,
    pub stop_sound: Key,
}

pub fn action_for(key: Key, keys: &ActionKeys, board: &crate::sounds::SoundBoard) -> Option<Action> {
    if key == keys.profile {
        Some(Action::Profile)
    } else if key == keys.stop_sound {
        Some(Action::StopSound)
    } else {
        board.key_for(key).map(Action::Sound)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkEvent {
    Pressed,
    Released(Instant),
}

/// Turns key-state samples into press/release events, gated by "is the game focused".
#[derive(Debug, Default)]
pub struct TalkController {
    holding: bool,
    /// Pressed while not allowed (or lost focus while held): ignore until the key is up.
    blocked: bool,
}

impl TalkController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, key_down: bool, allowed: bool, now: Instant) -> Option<TalkEvent> {
        if !key_down {
            self.blocked = false;
            if self.holding {
                self.holding = false;
                return Some(TalkEvent::Released(now));
            }
            return None;
        }
        if self.blocked {
            return None;
        }
        if self.holding {
            if !allowed {
                self.holding = false;
                self.blocked = true;
                return Some(TalkEvent::Released(now));
            }
            return None;
        }
        if allowed {
            self.holding = true;
            Some(TalkEvent::Pressed)
        } else {
            self.blocked = true;
            None
        }
    }
}

/// A single-press key (switch profile, later soundboard): fires once when pressed while allowed.
#[derive(Debug, Default)]
pub struct TapDetector {
    /// Down since the last poll; a press counts only on its first poll.
    held: bool,
}

impl TapDetector {
    pub fn update(&mut self, down: bool, allowed: bool) -> bool {
        if !down {
            self.held = false;
            return false;
        }
        if self.held {
            return false;
        }
        self.held = true;
        allowed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Talk(TalkEvent),
    Tap(Key),
}

/// Polls the keys every 5 ms on its own thread and reports talk and tap events.
pub struct KeyPoller {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl KeyPoller {
    /// `allowed` is only called while some watched key is down, at most once per poll.
    pub fn spawn(
        talk: Key,
        taps: Vec<Key>,
        mut allowed: impl FnMut() -> bool + Send + 'static,
        mut on_event: impl FnMut(KeyEvent) + Send + 'static,
    ) -> KeyPoller {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("keys".into())
            .spawn(move || {
                let mut controller = TalkController::new();
                let mut detectors: Vec<(Key, TapDetector)> =
                    taps.into_iter().map(|k| (k, TapDetector::default())).collect();
                while !stop2.load(Ordering::Relaxed) {
                    let talk_down = is_key_down(talk);
                    let tap_down: Vec<bool> = detectors.iter().map(|(k, _)| is_key_down(*k)).collect();
                    let ok = (talk_down || tap_down.contains(&true)) && allowed();
                    if let Some(event) = controller.update(talk_down, ok, Instant::now()) {
                        on_event(KeyEvent::Talk(event));
                    }
                    for ((key, detector), down) in detectors.iter_mut().zip(tap_down) {
                        if detector.update(down, ok) {
                            on_event(KeyEvent::Tap(*key));
                        }
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
            })
            .expect("spawn talk-key thread");
        KeyPoller { stop, thread: Some(thread) }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn is_key_down(key: Key) -> bool {
    // High bit = currently down. Read-only: no hook, nothing suppressed.
    let state = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(key.0) };
    (state as u16 & 0x8000) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_and_release_while_allowed() {
        let mut c = TalkController::new();
        let t = Instant::now();
        assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
        assert_eq!(c.update(true, true, t), None); // held: no repeat
        assert!(matches!(c.update(false, true, t), Some(TalkEvent::Released(_))));
        assert_eq!(c.update(false, true, t), None);
    }

    #[test]
    fn press_outside_game_is_ignored_until_key_up() {
        let mut c = TalkController::new();
        let t = Instant::now();
        assert_eq!(c.update(true, false, t), None);
        assert_eq!(c.update(true, true, t), None); // game focused mid-hold: still ignored
        assert_eq!(c.update(false, true, t), None);
        assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
    }

    #[test]
    fn losing_focus_while_held_releases_and_blocks() {
        let mut c = TalkController::new();
        let t = Instant::now();
        c.update(true, true, t);
        assert!(matches!(c.update(true, false, t), Some(TalkEvent::Released(_))));
        assert_eq!(c.update(true, true, t), None);
        assert_eq!(c.update(false, true, t), None);
        assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
    }

    #[test]
    fn tap_fires_once_per_press() {
        let mut t = TapDetector::default();
        assert!(t.update(true, true));
        assert!(!t.update(true, true));
        assert!(!t.update(true, true));
        assert!(!t.update(false, true));
        assert!(t.update(true, true));
    }

    #[test]
    fn tap_outside_game_is_ignored_until_key_up() {
        let mut t = TapDetector::default();
        assert!(!t.update(true, false));
        assert!(!t.update(true, true)); // game focused mid-hold: still ignored
        assert!(!t.update(false, true));
        assert!(t.update(true, true));
    }

    #[test]
    fn parses_key_names() {
        assert_eq!(Key::parse("t"), Some(Key(0x54)));
        assert_eq!(Key::parse("T"), Some(Key(0x54)));
        assert_eq!(Key::parse("F6"), Some(Key(0x75)));
        assert_eq!(Key::parse("f12"), Some(Key(0x7B)));
        assert_eq!(Key::parse("Num0"), Some(Key(0x60)));
        assert_eq!(Key::parse("num9"), Some(Key(0x69)));
        assert_eq!(Key::parse("ctrl+t"), None);
    }

    fn board(keys: &[&str]) -> crate::sounds::SoundBoard {
        let sounds = keys
            .iter()
            .map(|k| crate::sounds::SoundEntry { name: k.to_string(), emoji: "🔊".into(), file: format!("{k}.wav"), key: k.to_string() })
            .collect();
        crate::sounds::SoundBoard { sounds }
    }

    fn action_keys() -> ActionKeys {
        ActionKeys { profile: Key::parse("F6").unwrap(), stop_sound: Key::parse("Num0").unwrap() }
    }

    #[test]
    fn action_for_maps_profile_stop_and_sounds() {
        let b = board(&["Num1", "Num3"]);
        let k = |n: &str| Key::parse(n).unwrap();
        assert_eq!(action_for(k("F6"), &action_keys(), &b), Some(Action::Profile));
        assert_eq!(action_for(k("Num0"), &action_keys(), &b), Some(Action::StopSound));
        assert_eq!(action_for(k("Num1"), &action_keys(), &b), Some(Action::Sound(0)));
        assert_eq!(action_for(k("Num3"), &action_keys(), &b), Some(Action::Sound(1)));
    }

    #[test]
    fn sound_key_without_a_sound_does_nothing() {
        let b = board(&["Num1"]);
        assert_eq!(action_for(Key::parse("Num2").unwrap(), &action_keys(), &b), None);
        assert_eq!(action_for(Key::parse("A").unwrap(), &action_keys(), &b), None);
    }

    #[test]
    fn sound_key_names_are_num1_to_num9() {
        let names: Vec<Key> = SOUND_KEYS.iter().map(|n| Key::parse(n).unwrap()).collect();
        assert_eq!(names.len(), 9);
        assert_eq!(names[0], Key(0x61));
        assert_eq!(names[8], Key(0x69));
        assert_eq!(Key::parse("F13"), None);
        assert_eq!(Key::parse(""), None);
    }
}
