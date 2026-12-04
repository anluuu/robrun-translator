//! Talk key: read-only polling of the key state (never sends or suppresses input).

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// A Windows virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key(pub i32);

impl Key {
    /// `A`–`Z`, `0`–`9` (the row above the letters), `F1`–`F12`, `Num0`–`Num9`
    /// (case-insensitive).
    pub fn parse(name: &str) -> Option<Key> {
        let upper = name.trim().to_ascii_uppercase();
        let b = upper.as_bytes();
        if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
            return Some(Key(b[0] as i32)); // VK_A..VK_Z and VK_0..VK_9 equal ASCII
        }
        if let Some(n) = upper.strip_prefix("NUM").and_then(|d| d.parse::<i32>().ok()) {
            return (0..=9).contains(&n).then_some(Key(0x60 + n)); // VK_NUMPAD0..9
        }
        if let Some(n) = upper.strip_prefix('F').and_then(|d| d.parse::<i32>().ok()) {
            return (1..=12).contains(&n).then_some(Key(0x70 + n - 1)); // VK_F1..F12
        }
        None
    }

    /// The name `parse` reads back: `A`, `7`, `F5`, `Num1`.
    pub fn name(self) -> String {
        match self.0 {
            0x30..=0x39 | 0x41..=0x5A => char::from(self.0 as u8).to_string(),
            0x60..=0x69 => format!("Num{}", self.0 - 0x60),
            0x70..=0x7B => format!("F{}", self.0 - 0x70 + 1),
            other => format!("0x{other:02X}"),
        }
    }
}

/// What a tapped key does (besides the talk key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Profile,
    StopSound,
    /// Index into the soundboard.
    Sound(usize),
}

pub fn action_for(key: Key, profile: Key, board: &crate::sounds::SoundBoard) -> Option<Action> {
    if key == profile {
        Some(Action::Profile)
    } else if Key::parse(&board.stop_key) == Some(key) {
        Some(Action::StopSound)
    } else {
        board.key_for(key).map(Action::Sound)
    }
}

/// The single-press keys the poller watches; the app changes them when the soundboard changes.
#[derive(Debug, Clone, Default)]
pub struct TapKeys(Arc<Mutex<Vec<Key>>>);

impl TapKeys {
    pub fn new(keys: Vec<Key>) -> TapKeys {
        TapKeys(Arc::new(Mutex::new(keys)))
    }

    pub fn set(&self, keys: Vec<Key>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    pub fn snapshot(&self) -> Vec<Key> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Makes `detectors` watch exactly `keys`. A kept key keeps its state; a new key starts as
/// held, so a key that is down when it is added (just pressed to pick it) fires only on the
/// next press.
fn sync_detectors(detectors: &mut Vec<(Key, TapDetector)>, keys: &[Key]) {
    detectors.retain(|(k, _)| keys.contains(k));
    for &key in keys {
        if !detectors.iter().any(|(k, _)| *k == key) {
            detectors.push((key, TapDetector { held: true }));
        }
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

    /// The talk key was changed: a hold of the old key ends now, and the new key counts only
    /// once it has been seen up (it may be down right now, just pressed to pick it).
    pub fn key_changed(&mut self, now: Instant) -> Option<TalkEvent> {
        self.blocked = true;
        if self.holding {
            self.holding = false;
            return Some(TalkEvent::Released(now));
        }
        None
    }
}

/// A key the settings can change while the key thread runs.
#[derive(Debug, Clone)]
pub struct SharedKey(Arc<AtomicI32>);

impl SharedKey {
    pub fn new(key: Key) -> SharedKey {
        SharedKey(Arc::new(AtomicI32::new(key.0)))
    }

    pub fn get(&self) -> Key {
        Key(self.0.load(Ordering::SeqCst))
    }

    pub fn set(&self, key: Key) {
        self.0.store(key.0, Ordering::SeqCst);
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
    /// `allowed` is only called while some watched key is down, at most once per poll. Changes
    /// to `taps` apply from the next poll (never waited for: a busy lock skips one check).
    pub fn spawn(
        talk: SharedKey,
        taps: TapKeys,
        mut allowed: impl FnMut() -> bool + Send + 'static,
        mut on_event: impl FnMut(KeyEvent) + Send + 'static,
    ) -> KeyPoller {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("keys".into())
            .spawn(move || {
                let mut controller = TalkController::new();
                let mut talk_key = talk.get();
                let mut watched: Vec<Key> = Vec::new();
                let mut detectors: Vec<(Key, TapDetector)> = Vec::new();
                while !stop2.load(Ordering::Relaxed) {
                    if let Ok(keys) = taps.0.try_lock()
                        && *keys != watched
                    {
                        watched.clone_from(&keys);
                        sync_detectors(&mut detectors, &watched);
                    }
                    if talk.get() != talk_key {
                        talk_key = talk.get();
                        if let Some(event) = controller.key_changed(Instant::now()) {
                            on_event(KeyEvent::Talk(event));
                        }
                    }
                    let talk_down = is_key_down(talk_key);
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
    fn changing_the_talk_key_releases_a_hold_on_the_old_one() {
        let mut c = TalkController::new();
        let t = Instant::now();
        assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
        assert!(matches!(c.key_changed(t), Some(TalkEvent::Released(_))));
        assert_eq!(c.update(true, true, t), None, "new key already down: wait for it to go up");
        assert_eq!(c.update(false, true, t), None);
        assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
        assert_eq!(TalkController::new().key_changed(t), None, "nothing held, nothing released");
    }

    #[test]
    fn shared_key_hands_over_the_new_key() {
        let k = SharedKey::new(Key::parse("T").unwrap());
        let other = k.clone();
        other.set(Key::parse("Y").unwrap());
        assert_eq!(k.get(), Key::parse("Y").unwrap());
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
        assert_eq!(Key::parse("F13"), None);
        assert_eq!(Key::parse(""), None);
    }

    #[test]
    fn parses_top_row_digits() {
        assert_eq!(Key::parse("0"), Some(Key(0x30)));
        assert_eq!(Key::parse("1"), Some(Key(0x31)));
        assert_eq!(Key::parse("9"), Some(Key(0x39)));
        assert_eq!(Key::parse("10"), None);
    }

    #[test]
    fn key_names_are_canonical() {
        for (typed, name) in [("a", "A"), ("7", "7"), ("f5", "F5"), ("num1", "Num1"), ("F12", "F12")] {
            assert_eq!(Key::parse(typed).unwrap().name(), name, "{typed}");
        }
    }

    fn board(keys: &[&str]) -> crate::sounds::SoundBoard {
        let sounds = keys
            .iter()
            .map(|k| crate::sounds::SoundEntry { name: k.to_string(), emoji: "🔊".into(), file: format!("{k}.wav"), key: k.to_string() })
            .collect();
        crate::sounds::SoundBoard { stop_key: "Num0".into(), sounds }
    }

    fn profile_key() -> Key {
        Key::parse("F6").unwrap()
    }

    #[test]
    fn action_for_maps_profile_stop_and_sounds() {
        let b = board(&["1", "Num3"]);
        let k = |n: &str| Key::parse(n).unwrap();
        assert_eq!(action_for(k("F6"), profile_key(), &b), Some(Action::Profile));
        assert_eq!(action_for(k("Num0"), profile_key(), &b), Some(Action::StopSound));
        assert_eq!(action_for(k("1"), profile_key(), &b), Some(Action::Sound(0)));
        assert_eq!(action_for(k("Num3"), profile_key(), &b), Some(Action::Sound(1)));
    }

    #[test]
    fn sound_key_without_a_sound_does_nothing() {
        let b = board(&["Num1", ""]);
        assert_eq!(action_for(Key::parse("Num2").unwrap(), profile_key(), &b), None);
        assert_eq!(action_for(Key::parse("A").unwrap(), profile_key(), &b), None);
    }

    #[test]
    fn a_key_added_while_held_does_not_fire_until_pressed_again() {
        let (a, b) = (Key(0x41), Key(0x42));
        let mut detectors = vec![(a, TapDetector::default())];
        sync_detectors(&mut detectors, &[a, b]);
        let added = &mut detectors.iter_mut().find(|(k, _)| *k == b).unwrap().1;
        assert!(!added.update(true, true), "down when it was added (just pressed to pick it)");
        assert!(!added.update(false, true));
        assert!(added.update(true, true));
    }

    #[test]
    fn kept_keys_keep_their_press_and_dropped_keys_go() {
        let (a, b) = (Key(0x41), Key(0x42));
        let mut detectors = vec![(a, TapDetector::default()), (b, TapDetector::default())];
        assert!(detectors[0].1.update(true, true));
        sync_detectors(&mut detectors, &[a]);
        assert_eq!(detectors.len(), 1);
        assert_eq!(detectors[0].0, a);
        assert!(!detectors[0].1.update(true, true), "same press, no second tap");
    }

    #[test]
    fn tap_keys_hand_over_the_new_list() {
        let taps = TapKeys::new(vec![Key(0x41)]);
        let shared = taps.clone();
        shared.set(vec![Key(0x41), Key(0x31)]);
        assert_eq!(taps.snapshot(), vec![Key(0x41), Key(0x31)]);
    }
}
