//! Minimal espeak-ng binding (loaded at runtime) that reproduces what
//! kokoro-onnx gets from `phonemizer.phonemize(text, "en-us",
//! preserve_punctuation=True, with_stress=True)`.
//!
//! espeak-ng keeps global state: load it once per process and use it from one thread.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

use libloading::Library;

use crate::EngineError;

type InitializeFn = unsafe extern "C" fn(c_int, c_int, *const c_char, c_int) -> c_int;
type SetVoiceByNameFn = unsafe extern "C" fn(*const c_char) -> c_int;
type TextToPhonemesFn = unsafe extern "C" fn(*mut *const c_void, c_int, c_int) -> *const c_char;

const AUDIO_OUTPUT_SYNCHRONOUS: c_int = 0x02;
const CHARS_UTF8: c_int = 1;
/// IPA output, with '_' between phonemes (removed afterwards, like phonemizer does).
const PHONEME_MODE: c_int = ((b'_' as c_int) << 8) | 0x02;
/// Marks phonemizer keeps in place while espeak drops them.
const PUNCTUATION: &str = ";:,.!?¡¿—…\"«»“”(){}[]";

fn err(what: impl std::fmt::Display) -> EngineError {
    EngineError::Model(format!("espeak: {what}"))
}

pub struct Espeak {
    _lib: Library,
    text_to_phonemes: TextToPhonemesFn,
}

impl Espeak {
    /// `dll` is espeak-ng.dll; `data_parent` is the folder that contains `espeak-ng-data`.
    pub fn load(dll: &Path, data_parent: &Path, voice: &str) -> Result<Self, EngineError> {
        // SAFETY: the symbols have the signatures declared above (espeak-ng's speak_lib.h).
        unsafe {
            let lib = Library::new(dll).map_err(|e| err(format!("não carregou {}: {e}", dll.display())))?;
            let initialize: InitializeFn = *lib.get::<InitializeFn>(b"espeak_Initialize\0").map_err(err)?;
            let set_voice: SetVoiceByNameFn = *lib.get::<SetVoiceByNameFn>(b"espeak_SetVoiceByName\0").map_err(err)?;
            let text_to_phonemes: TextToPhonemesFn =
                *lib.get::<TextToPhonemesFn>(b"espeak_TextToPhonemes\0").map_err(err)?;

            let path = CString::new(data_parent.to_string_lossy().as_bytes()).map_err(err)?;
            if initialize(AUDIO_OUTPUT_SYNCHRONOUS, 0, path.as_ptr(), 0) <= 0 {
                return Err(err(format!("não iniciou (dados em {})", data_parent.display())));
            }
            let voice = CString::new(voice).map_err(err)?;
            if set_voice(voice.as_ptr()) != 0 {
                return Err(err("voz en-us não encontrada"));
            }
            Ok(Self { _lib: lib, text_to_phonemes })
        }
    }

    /// Phonemes of a chunk with no punctuation.
    fn phonemize_plain(&self, text: &str) -> Result<String, EngineError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(String::new());
        }
        let c_text = CString::new(text).map_err(err)?;
        let mut ptr = c_text.as_ptr() as *const c_void;
        let mut parts = Vec::new();
        // espeak returns one clause per call and advances `ptr` until it is null.
        while !ptr.is_null() {
            // SAFETY: `ptr` points into `c_text`, which outlives the loop.
            let out = unsafe { (self.text_to_phonemes)(&mut ptr, CHARS_UTF8, PHONEME_MODE) };
            if out.is_null() {
                break;
            }
            parts.push(unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned());
        }
        let joined = parts.join(" ").replace('\n', " ").replace('_', "");
        Ok(joined.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// Phonemizes `text`, keeping punctuation marks where they were.
    pub fn phonemize(&self, text: &str) -> Result<String, EngineError> {
        let mut out = String::new();
        let mut chunk = String::new();
        let push_phonemes =|out: &mut String, chunk: &str| -> Result<(), EngineError> {
            let ph = self.phonemize_plain(chunk)?;
            if !ph.is_empty() {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push_str(&ph);
            }
            Ok(())
        };
        for ch in text.chars() {
            if PUNCTUATION.contains(ch) {
                push_phonemes(&mut out, &chunk)?;
                chunk.clear();
                out.push(ch);
                out.push(' ');
            } else {
                chunk.push(ch);
            }
        }
        push_phonemes(&mut out, &chunk)?;
        // phonemizer glues a mark to the word before it: "wˈɜːld ." -> "wˈɜːld."
        let mut cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
        for mark in PUNCTUATION.chars() {
            cleaned = cleaned.replace(&format!(" {mark}"), &mark.to_string());
        }
        Ok(cleaned.trim().to_string())
    }
}
