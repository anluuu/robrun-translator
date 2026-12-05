//! What the status window over the game shows, and for how long. Pure logic: the app ticks it.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::pipeline::Notification;

/// States that last until `Ready` give up after this, so a lost `Ready` never pins the window.
const STICKY_MAX: Duration = Duration::from_secs(25);
const SENT_AFTER_READY: Duration = Duration::from_secs(3);
const IGNORED_FOR: Duration = Duration::from_secs(3);
const PROFILE_FOR: Duration = Duration::from_secs(2);
const PROBLEM_FOR: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OverlayKind {
    Recording,
    Live,
    Working,
    Sent,
    Ignored,
    Profile,
    Error,
    Warning,
}

impl OverlayKind {
    /// Ends at `Ready` (a sent phrase lingers a little first).
    fn sticky(self) -> bool {
        matches!(self, OverlayKind::Recording | OverlayKind::Live | OverlayKind::Working | OverlayKind::Sent)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverlayView {
    pub kind: OverlayKind,
    pub text: String,
    /// Emoji and name of the profile speaking; empty when the view is the profile itself.
    pub profile: String,
}

/// The newest event wins; each view has its own deadline.
#[derive(Default)]
pub struct OverlayModel {
    view: Option<OverlayView>,
    until: Option<Instant>,
}

impl OverlayModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_notification(&mut self, n: &Notification, profile: &str, now: Instant) {
        let (kind, text) = match n {
            Notification::Recording => (OverlayKind::Recording, "● gravando…".to_string()),
            Notification::Live => (OverlayKind::Live, "● ao vivo".to_string()),
            Notification::Translating => (OverlayKind::Working, "traduzindo…".to_string()),
            Notification::Speaking { en, .. } => (OverlayKind::Sent, format!("→ {en}")),
            Notification::Ignored { reason, .. } => {
                (OverlayKind::Ignored, format!("ignorado ({})", reason.label_pt()))
            }
            Notification::Error { message } => (OverlayKind::Error, message.clone()),
            Notification::Warning { message } => (OverlayKind::Warning, message.clone()),
            Notification::Ready => {
                self.on_ready(now);
                return;
            }
            Notification::Previewing { .. } => return,
        };
        let lasts = match kind {
            OverlayKind::Ignored => IGNORED_FOR,
            OverlayKind::Error | OverlayKind::Warning => PROBLEM_FOR,
            _ => STICKY_MAX,
        };
        self.show(OverlayView { kind, text, profile: profile.to_string() }, now + lasts);
    }

    pub fn on_profile(&mut self, profile: &str, now: Instant) {
        let view = OverlayView { kind: OverlayKind::Profile, text: profile.to_string(), profile: String::new() };
        self.show(view, now + PROFILE_FOR);
    }

    /// What to show now; None = hidden. `may_show` = the focus rule allows it. Deadlines run
    /// while hidden, so a view that comes back after its time is gone.
    pub fn view(&mut self, now: Instant, may_show: bool) -> Option<OverlayView> {
        if self.until.is_some_and(|until| now >= until) {
            self.view = None;
            self.until = None;
        }
        self.view.clone().filter(|_| may_show)
    }

    /// A sent phrase lingers 3 s; recording, live and working end; timed views keep their time.
    fn on_ready(&mut self, now: Instant) {
        match self.view.as_ref().map(|v| v.kind) {
            Some(OverlayKind::Sent) => self.until = Some(now + SENT_AFTER_READY),
            Some(kind) if kind.sticky() => {
                self.view = None;
                self.until = None;
            }
            _ => {}
        }
    }

    fn show(&mut self, view: OverlayView, until: Instant) {
        self.view = Some(view);
        self.until = Some(until);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::pipeline::Notification;
    use crate::text::DiscardReason;

    const MICHAEL: &str = "🎩 Michael";

    fn secs(s: f32) -> Duration {
        Duration::from_secs_f32(s)
    }

    fn shown(m: &mut OverlayModel, now: Instant) -> Option<(OverlayKind, String)> {
        m.view(now, true).map(|v| (v.kind, v.text))
    }

    #[test]
    fn recording_shows_until_ready() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Recording, MICHAEL, t);
        let v = m.view(t + secs(10.0), true).unwrap();
        assert_eq!((v.kind, v.text.as_str(), v.profile.as_str()), (OverlayKind::Recording, "● gravando…", MICHAEL));
        m.on_notification(&Notification::Live, MICHAEL, t);
        assert_eq!(shown(&mut m, t), Some((OverlayKind::Live, "● ao vivo".into())));
        m.on_notification(&Notification::Ready, MICHAEL, t + secs(11.0));
        assert_eq!(shown(&mut m, t + secs(11.0)), None);
    }

    #[test]
    fn sent_phrase_stays_3_s_after_ready() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Translating, MICHAEL, t);
        assert_eq!(shown(&mut m, t), Some((OverlayKind::Working, "traduzindo…".into())));
        m.on_notification(&Notification::Speaking { en: "push now".into(), latency_ms: 900 }, MICHAEL, t);
        assert_eq!(shown(&mut m, t + secs(10.0)), Some((OverlayKind::Sent, "→ push now".into())), "while it plays");
        m.on_notification(&Notification::Ready, MICHAEL, t + secs(10.0));
        assert_eq!(shown(&mut m, t + secs(12.9)).map(|v| v.0), Some(OverlayKind::Sent));
        assert_eq!(shown(&mut m, t + secs(13.1)), None);
    }

    #[test]
    fn ignored_shows_the_reason_for_3_s() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Ignored { reason: DiscardReason::TooShort, en: None }, MICHAEL, t);
        m.on_notification(&Notification::Ready, MICHAEL, t);
        assert_eq!(shown(&mut m, t + secs(2.9)), Some((OverlayKind::Ignored, "ignorado (fala curta demais)".into())));
        assert_eq!(shown(&mut m, t + secs(3.1)), None);
    }

    #[test]
    fn profile_change_shows_2_s() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_profile("🤖 Robô", t);
        let v = m.view(t + secs(1.9), true).unwrap();
        assert_eq!((v.kind, v.text.as_str(), v.profile.as_str()), (OverlayKind::Profile, "🤖 Robô", ""));
        assert_eq!(shown(&mut m, t + secs(2.1)), None);
    }

    #[test]
    fn errors_stay_8_s_even_after_ready() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Error { message: "Kokoro caiu".into() }, MICHAEL, t);
        m.on_notification(&Notification::Ready, MICHAEL, t + secs(1.0));
        assert_eq!(shown(&mut m, t + secs(7.9)), Some((OverlayKind::Error, "Kokoro caiu".into())));
        assert_eq!(shown(&mut m, t + secs(8.1)), None);
        m.on_notification(&Notification::Warning { message: "Fone desligado".into() }, MICHAEL, t);
        m.on_notification(&Notification::Ready, MICHAEL, t);
        assert_eq!(shown(&mut m, t + secs(7.9)).map(|v| v.0), Some(OverlayKind::Warning));
        assert_eq!(shown(&mut m, t + secs(8.1)), None);
    }

    #[test]
    fn sticky_states_give_up_after_25_s() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Recording, MICHAEL, t);
        assert!(m.view(t + secs(24.9), true).is_some());
        assert_eq!(m.view(t + secs(25.1), true), None);
    }

    #[test]
    fn nothing_shows_when_focus_does_not_allow() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Speaking { en: "heal me".into(), latency_ms: 700 }, MICHAEL, t);
        m.on_notification(&Notification::Ready, MICHAEL, t);
        assert_eq!(m.view(t + secs(1.0), false), None);
        assert_eq!(shown(&mut m, t + secs(2.0)), Some((OverlayKind::Sent, "→ heal me".into())));
        assert_eq!(m.view(t + secs(3.1), true), None, "the timer kept running while hidden");
    }

    #[test]
    fn previews_change_nothing() {
        let (mut m, t) = (OverlayModel::new(), Instant::now());
        m.on_notification(&Notification::Previewing { en: "Enemy on the left".into(), latency_ms: 400 }, MICHAEL, t);
        assert_eq!(m.view(t, true), None);
        m.on_notification(&Notification::Recording, MICHAEL, t);
        m.on_notification(&Notification::Previewing { en: "Enemy on the left".into(), latency_ms: 400 }, MICHAEL, t);
        assert_eq!(shown(&mut m, t).map(|v| v.0), Some(OverlayKind::Recording));
    }
}
