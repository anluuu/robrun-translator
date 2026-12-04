//! Opening a new set of audio devices and swapping it in, so the models never reload.

use std::sync::Arc;

use rrt_engine::devices::{default_device_names, list_devices, resolve_all};
use rrt_engine::live::{LiveChain, LiveSink};
use rrt_engine::output::{MixPlayer, MixerOutput, OutputSide};
use rrt_engine::profiles::Profile;
use rrt_engine::recorder::Recorder;
use rrt_engine::{EngineError, Settings};

pub const RELEASE_T_TO_SWAP: &str = "Solte o T antes de trocar.";

/// Ok(true) when the new settings need the audio devices reopened. A device change waits for
/// T to be released, so a take never loses its mic halfway.
pub fn plan_swap(old: &Settings, new: &Settings, talk_held: bool) -> Result<bool, String> {
    if !old.audio_differs(new) {
        return Ok(false);
    }
    if talk_held {
        return Err(RELEASE_T_TO_SWAP.to_string());
    }
    Ok(true)
}

/// Where live voice goes while translation is off.
pub struct LiveOutputs {
    cable: LiveSink,
    cable_rate: u32,
    monitor: Option<LiveSink>,
}

impl LiveOutputs {
    pub fn chain(&self, mic_rate: u32, profile: &Profile) -> LiveChain {
        LiveChain::new(mic_rate, self.cable_rate, profile, self.cable.clone(), self.monitor.clone())
    }
}

/// What T and the voice test use; replaced as a whole when the devices change.
pub struct AudioParts {
    pub recorder: Arc<Recorder>,
    pub live: LiveOutputs,
}

/// A freshly opened set of devices, not in use yet.
pub struct AudioSet {
    pub parts: AudioParts,
    pub cable: Arc<MixerOutput>,
    pub headset: Option<Arc<MixerOutput>>,
    /// Problems that still let the voice reach the game (headset, live monitor).
    pub warnings: Vec<String>,
}

impl AudioSet {
    /// Opens the mic, then the CABLE, then the headset. If the mic or the CABLE fails, whatever
    /// opened closes again and nothing in use is touched.
    pub fn open(settings: &Settings) -> Result<AudioSet, EngineError> {
        let (default_in, default_out) = default_device_names();
        let devices = resolve_all(settings, &list_devices(), default_in.as_deref(), default_out.as_deref())?;
        let recorder = Arc::new(Recorder::open(&devices.mic, settings.max_speech_s)?);
        let cable = Arc::new(MixerOutput::open(&devices.cable, settings.cable_volume)?);
        let mut warnings = Vec::new();
        let headset = match devices.headset.and_then(|headset| MixerOutput::open(&headset, settings.headset_volume)) {
            Ok(out) => Some(Arc::new(out)),
            Err(_) if !settings.use_headset => None,
            Err(e) => {
                warnings.push(format!("Fone desligado: {e}. A voz continua indo para o jogo."));
                None
            }
        };
        // Live voice on the headset only when asked for, and only at the CABLE's rate (one
        // chain feeds both rings).
        let monitor = match (&headset, settings.monitor_live_voice) {
            (Some(h), true) if h.rate() == cable.rate() => Some(h.live_sink()),
            (Some(_), true) => {
                warnings.push("Ouvir minha voz ao vivo desligado: o fone usa outra taxa de amostragem que o CABLE.".into());
                None
            }
            _ => None,
        };
        let live = LiveOutputs { cable: cable.live_sink(), cable_rate: cable.rate(), monitor };
        Ok(AudioSet { parts: AudioParts { recorder, live }, cable, headset, warnings })
    }

    /// The player plays on the new outputs and T records from the new mic. A phrase or sound
    /// still on the old outputs is cut (it counts as finished). Returns the warnings.
    pub fn swap_into(self, player: &MixPlayer, audio: &mut AudioParts) -> Vec<String> {
        player.replace_outputs(self.cable, self.headset.map(|h| h as Arc<dyn OutputSide>));
        *audio = self.parts;
        self.warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_volumes_changed_needs_no_reopen() {
        let old = Settings::default();
        let new = Settings { cable_volume: 0.5, headset_volume: 0.2, ..Settings::default() };
        assert_eq!(plan_swap(&old, &new, true), Ok(false));
    }

    #[test]
    fn another_mic_reopens_the_audio() {
        let old = Settings::default();
        let new = Settings { mic: "Headset Mic".into(), ..Settings::default() };
        assert_eq!(plan_swap(&old, &new, false), Ok(true));
    }

    #[test]
    fn device_change_waits_for_t_to_be_released() {
        let old = Settings::default();
        let new = Settings { headset: "Fone".into(), ..Settings::default() };
        assert_eq!(plan_swap(&old, &new, true), Err(RELEASE_T_TO_SWAP.to_string()));
    }

    /// The mic is opened first, so this fails before the CABLE is ever opened.
    #[test]
    fn failed_reopen_keeps_the_old_audio() {
        let new = Settings { mic: "nao-existe-123".into(), ..Settings::default() };
        let Err(e) = AudioSet::open(&new) else { panic!("a mic that does not exist opened") };
        assert!(e.to_string().contains("nao-existe-123"), "{e}");
    }
}
