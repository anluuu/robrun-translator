//! Reads one voice from Kokoro's voices-v1.0.bin (a NumPy .npz: a zip of .npy files).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::EngineError;

pub const STYLE_DIM: usize = 256;

/// Style table of one voice: row `n - 1` is the style for `n` tokens.
pub struct VoiceStyles {
    data: Vec<f32>,
    rows: usize,
}

fn bad(npz: &Path, what: impl std::fmt::Display) -> EngineError {
    EngineError::Model(format!("arquivo de vozes {} inválido: {what}", npz.display()))
}

/// The English voices in the file (`a`merican/`b`ritish, `f`emale/`m`ale), sorted.
pub fn list_english_voices(npz: &Path) -> Result<Vec<String>, EngineError> {
    let file = File::open(npz).map_err(|e| EngineError::Model(format!("não abri {}: {e}", npz.display())))?;
    let zip = zip::ZipArchive::new(file).map_err(|e| bad(npz, e))?;
    let mut voices: Vec<String> = zip
        .file_names()
        .filter_map(|n| Some(n.ok()?.to_string().strip_suffix(".npy")?.to_string()))
        .filter(|n| {
            let b = n.as_bytes();
            b.len() > 3 && matches!(b[0], b'a' | b'b') && matches!(b[1], b'f' | b'm') && b[2] == b'_'
        })
        .collect();
    voices.sort();
    Ok(voices)
}

impl VoiceStyles {
    pub fn load(npz: &Path, voice: &str) -> Result<Self, EngineError> {
        let file = File::open(npz).map_err(|e| EngineError::Model(format!("não abri {}: {e}", npz.display())))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| bad(npz, e))?;
        let mut bytes = Vec::new();
        zip.by_name(&format!("{voice}.npy"))
            .map_err(|_| EngineError::Model(format!("voz {voice} não existe")))?
            .read_to_end(&mut bytes)
            .map_err(|e| bad(npz, e))?;

        if bytes.len() < 12 || &bytes[..6] != b"\x93NUMPY" {
            return Err(bad(npz, "não é .npy"));
        }
        let (header_len, start) = match bytes[6] {
            1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10),
            _ => (u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize, 12),
        };
        let header = bytes
            .get(start..start + header_len)
            .and_then(|h| std::str::from_utf8(h).ok())
            .ok_or_else(|| bad(npz, "cabeçalho"))?;
        if !header.contains("'<f4'") || header.contains("'fortran_order': True") {
            return Err(bad(npz, header));
        }
        let data: Vec<f32> = bytes[start + header_len..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        if data.is_empty() || data.len() % STYLE_DIM != 0 {
            return Err(bad(npz, format!("tamanho {} não é múltiplo de {STYLE_DIM}", data.len())));
        }
        Ok(Self { rows: data.len() / STYLE_DIM, data })
    }

    pub fn for_tokens(&self, n_tokens: usize) -> &[f32] {
        let row = n_tokens.clamp(1, self.rows) - 1;
        &self.data[row * STYLE_DIM..(row + 1) * STYLE_DIM]
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// A .npz holding one float32 array of shape (rows, 1, 256) named `name.npy`.
    fn npz_with(name: &str, rows: usize) -> tempfile::NamedTempFile {
        npz_with_all(&[name], rows)
    }

    /// Same, one array per name.
    fn npz_with_all(names: &[&str], rows: usize) -> tempfile::NamedTempFile {
        let npy = npy_bytes(rows);
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        for name in names {
            zip.start_file(format!("{name}.npy"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(&npy).unwrap();
        }
        zip.finish().unwrap();
        file
    }

    fn npy_bytes(rows: usize) -> Vec<u8> {
        let mut header = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': ({rows}, 1, {STYLE_DIM}), }}");
        while (10 + header.len() + 1) % 64 != 0 {
            header.push(' ');
        }
        header.push('\n');
        let mut npy = b"\x93NUMPY\x01\x00".to_vec();
        npy.extend_from_slice(&(header.len() as u16).to_le_bytes());
        npy.extend_from_slice(header.as_bytes());
        for r in 0..rows {
            for c in 0..STYLE_DIM {
                npy.extend_from_slice(&((r * 1000 + c) as f32).to_le_bytes());
            }
        }
        npy
    }

    #[test]
    fn lists_only_english_voices_sorted() {
        let f = npz_with_all(&["pf_dora", "am_adam", "af_bella", "zm_yunxi"], 1);
        assert_eq!(list_english_voices(f.path()).unwrap(), ["af_bella", "am_adam"]);
    }

    #[test]
    fn style_row_follows_token_count_and_clamps() {
        let f = npz_with("x", 3);
        let v = VoiceStyles::load(f.path(), "x").unwrap();
        assert_eq!(v.for_tokens(1)[0], 0.0);
        assert_eq!(v.for_tokens(2)[1], 1001.0);
        assert_eq!(v.for_tokens(999)[0], 2000.0);
        assert_eq!(v.for_tokens(0)[0], 0.0);
        assert_eq!(v.for_tokens(1).len(), STYLE_DIM);
    }

    #[test]
    fn unknown_voice_names_it() {
        let f = npz_with("x", 1);
        let e = VoiceStyles::load(f.path(), "xx_nobody").err().unwrap();
        assert!(e.to_string().contains("xx_nobody"), "{e}");
    }
}
