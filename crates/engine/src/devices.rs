//! Finds the mic, the virtual cable and the headset by a piece of their name.

use cpal::traits::{DeviceTrait, HostTrait};

use crate::{EngineError, Settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub input: bool,
    pub output: bool,
}

/// All devices of the default host (WASAPI on Windows).
pub fn list_devices() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    let Ok(devices) = host.devices() else { return Vec::new() };
    devices
        .map(|d| DeviceInfo { name: d.to_string(), input: d.supports_input(), output: d.supports_output() })
        .collect()
}

/// Names of Windows' default (input, output) devices.
pub fn default_device_names() -> (Option<String>, Option<String>) {
    let host = cpal::default_host();
    (host.default_input_device().map(|d| d.to_string()), host.default_output_device().map(|d| d.to_string()))
}

/// Finds a device by a case-insensitive piece of its name; an empty query means `default`.
pub fn resolve_device(
    query: &str,
    want_output: bool,
    all: &[DeviceInfo],
    default: Option<&str>,
) -> Result<String, EngineError> {
    let kind = if want_output { "saída" } else { "entrada" };
    let candidates: Vec<&DeviceInfo> = all.iter().filter(|d| if want_output { d.output } else { d.input }).collect();
    let query = query.trim();
    if query.is_empty() {
        return default
            .map(str::to_string)
            .ok_or_else(|| EngineError::Device(format!("o Windows não tem um dispositivo de {kind} padrão")));
    }
    let needle = query.to_lowercase();
    if let Some(d) = candidates.iter().find(|d| d.name.to_lowercase().contains(&needle)) {
        return Ok(d.name.clone());
    }
    let names: Vec<&str> = candidates.iter().map(|d| d.name.as_str()).collect();
    Err(EngineError::Device(format!(
        "não achei \"{query}\" entre os dispositivos de {kind}: {}",
        if names.is_empty() { "nenhum".to_string() } else { names.join(", ") }
    )))
}

/// The cpal device with exactly this name.
pub(crate) fn find_device(name: &str, output: bool) -> Result<cpal::Device, EngineError> {
    let host = cpal::default_host();
    let devices = host.devices().map_err(|e| EngineError::Device(format!("não consegui listar o áudio: {e}")))?;
    devices
        .filter(|d| if output { d.supports_output() } else { d.supports_input() })
        .find(|d| d.to_string() == name)
        .ok_or_else(|| EngineError::Device(format!("o dispositivo \"{name}\" sumiu (desconectado?)")))
}

/// Whether a stream error means the device is gone. A glitch (Windows late with a buffer,
/// common while the game loads the PC), an automatic reroute or a moment of "busy" is not:
/// the stream keeps running.
pub(crate) fn stream_error_is_fatal(kind: cpal::ErrorKind) -> bool {
    !matches!(kind, cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::DeviceBusy)
}

/// Keeps a cpal stream alive on its own thread (streams are not `Send` on every backend)
/// until the guard is dropped. `build` runs on that thread and may hand a value back.
pub(crate) struct StreamGuard {
    _stop: std::sync::mpsc::Sender<()>,
}

pub(crate) fn hold_stream<R: Send + 'static>(
    build: impl FnOnce() -> Result<(cpal::Stream, R), EngineError> + Send + 'static,
) -> Result<(StreamGuard, R), EngineError> {
    use cpal::traits::StreamTrait;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("audio-stream".into())
        .spawn(move || {
            let (stream, value) = match build() {
                Ok(ok) => ok,
                Err(e) => return drop(ready_tx.send(Err(e))),
            };
            if let Err(e) = stream.play() {
                return drop(ready_tx.send(Err(EngineError::Device(format!("não consegui iniciar o áudio: {e}")))));
            }
            let _ = ready_tx.send(Ok(value));
            let _ = stop_rx.recv(); // returns when the guard is dropped
            drop(stream);
        })
        .map_err(|e| EngineError::Device(format!("thread de áudio: {e}")))?;
    let value = ready_rx.recv().map_err(|_| EngineError::Device("a thread de áudio caiu".into()))??;
    Ok((StreamGuard { _stop: stop_tx }, value))
}

#[derive(Debug)]
pub struct Devices {
    pub mic: String,
    pub cable: String,
    /// Optional: without it the voice still goes to the game, so its problem is only a warning.
    pub headset: Result<String, EngineError>,
}

/// An empty mic/headset means the Windows default. Mic and cable are required.
pub fn resolve_all(
    s: &Settings,
    all: &[DeviceInfo],
    default_in: Option<&str>,
    default_out: Option<&str>,
) -> Result<Devices, EngineError> {
    let mic = resolve_device(&s.mic, false, all, default_in)?;
    let cable = resolve_device(&s.cable, true, all, None)?;
    if !s.use_headset {
        let headset = Err(EngineError::Device("fone desligado nas configurações".into()));
        return Ok(Devices { mic, cable, headset });
    }
    let headset = resolve_device(&s.headset, true, all, default_out).and_then(|headset| {
        if headset == cable {
            // Never play the quiet headset copy into the game.
            Err(EngineError::Device(format!(
                "o fone está apontando para o CABLE ({cable}); escolha o seu fone em headset no settings.toml"
            )))
        } else {
            Ok(headset)
        }
    });
    Ok(Devices { mic, cable, headset })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn glitches_and_reroutes_are_not_fatal() {
        for kind in [cpal::ErrorKind::Xrun, cpal::ErrorKind::DeviceChanged, cpal::ErrorKind::DeviceBusy] {
            assert!(!stream_error_is_fatal(kind), "{kind:?}");
        }
    }

    #[test]
    fn losing_the_device_is_fatal() {
        for kind in [cpal::ErrorKind::DeviceNotAvailable, cpal::ErrorKind::StreamInvalidated, cpal::ErrorKind::Other] {
            assert!(stream_error_is_fatal(kind), "{kind:?}");
        }
    }

    fn out(name: &str) -> DeviceInfo {
        DeviceInfo { name: name.into(), input: false, output: true }
    }
    fn inp(name: &str) -> DeviceInfo {
        DeviceInfo { name: name.into(), input: true, output: false }
    }
    fn devs() -> Vec<DeviceInfo> {
        vec![out("CABLE Input (VB-Audio Virtual Cable)"), out("Fones (HyperX Cloud II)"), inp("Microfone (fifine)")]
    }

    #[test]
    fn substring_match_is_case_insensitive() {
        assert_eq!(resolve_device("hyperx", true, &devs(), None).unwrap(), "Fones (HyperX Cloud II)");
    }

    #[test]
    fn matches_only_the_wanted_direction() {
        assert!(resolve_device("fifine", true, &devs(), None).is_err());
        assert_eq!(resolve_device("fifine", false, &devs(), None).unwrap(), "Microfone (fifine)");
    }

    #[test]
    fn empty_query_uses_the_default() {
        assert_eq!(resolve_device("", false, &devs(), Some("Microfone (fifine)")).unwrap(), "Microfone (fifine)");
        assert!(resolve_device("", false, &devs(), None).is_err());
    }

    #[test]
    fn headset_defaulting_to_cable_is_a_headset_error() {
        let s = Settings { headset: "".into(), ..Default::default() };
        let d = resolve_all(&s, &devs(), Some("Microfone (fifine)"), Some("CABLE Input (VB-Audio Virtual Cable)"))
            .unwrap();
        let e = d.headset.unwrap_err();
        assert!(e.to_string().contains("CABLE"), "{e}");
        assert_eq!(d.cable, "CABLE Input (VB-Audio Virtual Cable)");
    }

    #[test]
    fn unplugged_headset_keeps_mic_and_cable() {
        let s = Settings { headset: "logitech".into(), ..Default::default() };
        let d = resolve_all(&s, &devs(), Some("Microfone (fifine)"), None).unwrap();
        assert_eq!(d.mic, "Microfone (fifine)");
        assert_eq!(d.cable, "CABLE Input (VB-Audio Virtual Cable)");
        assert!(d.headset.unwrap_err().to_string().contains("logitech"));
    }

    #[test]
    fn missing_cable_is_still_fatal() {
        let s = Settings { cable: "nao-existe".into(), headset: "hyperx".into(), ..Default::default() };
        assert!(resolve_all(&s, &devs(), Some("Microfone (fifine)"), None).is_err());
    }

    #[test]
    fn resolves_all_three() {
        let s = Settings { mic: "".into(), headset: "hyperx".into(), ..Default::default() };
        let d = resolve_all(&s, &devs(), Some("Microfone (fifine)"), None).unwrap();
        assert_eq!(d.mic, "Microfone (fifine)");
        assert_eq!(d.cable, "CABLE Input (VB-Audio Virtual Cable)");
        assert_eq!(d.headset.unwrap(), "Fones (HyperX Cloud II)");
    }

    #[test]
    fn unknown_device_lists_names() {
        let e = resolve_device("xyz", true, &devs(), None).unwrap_err();
        assert!(e.to_string().contains("HyperX"), "{e}");
        assert!(e.to_string().contains("xyz"), "{e}");
    }
}
