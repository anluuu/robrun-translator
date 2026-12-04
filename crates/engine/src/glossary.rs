//! Slang glossary: "how you say it" → "how it should come out in English".
//! The English side becomes a hint (initial prompt) for Whisper.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::EngineError;

/// More than this and the hint gets longer than Whisper's prompt is useful for.
const MAX_TERMS: usize = 100;

/// Serialized for the window as `{ "terms": [[pt, en], …] }`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Glossary {
    pub terms: Vec<(String, String)>,
}

impl Glossary {
    /// Both sides filled in, each Portuguese term once (ignoring case), at most 100 terms.
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.terms.len() > MAX_TERMS {
            return Err(EngineError::Glossary(format!("no máximo {MAX_TERMS} termos no glossário")));
        }
        let mut seen: Vec<String> = Vec::new();
        for (pt, en) in &self.terms {
            let pt = pt.trim();
            if pt.is_empty() {
                return Err(EngineError::Glossary("tem um termo vazio no glossário".into()));
            }
            if en.trim().is_empty() {
                return Err(EngineError::Glossary(format!("\"{pt}\" precisa de um texto em inglês")));
            }
            let key = pt.to_lowercase();
            if seen.contains(&key) {
                return Err(EngineError::Glossary(format!("\"{pt}\" aparece duas vezes no glossário")));
            }
            seen.push(key);
        }
        Ok(())
    }

    /// Writes the `[termos]` table in this order (trimmed); nothing is written if invalid.
    pub fn save(&self, path: &Path) -> Result<(), EngineError> {
        self.validate()?;
        let fail = |e: &dyn std::fmt::Display| EngineError::Glossary(format!("não consegui salvar {}: {e}", path.display()));
        let mut termos = toml::Table::new();
        for (pt, en) in &self.terms {
            termos.insert(pt.trim().to_string(), toml::Value::String(en.trim().to_string()));
        }
        let mut doc = toml::Table::new();
        doc.insert("termos".into(), toml::Value::Table(termos));
        let text = toml::to_string(&doc).map_err(|e| fail(&e))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| fail(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| fail(&e))
    }

    /// Reads the `[termos]` table; a missing file is an empty glossary.
    pub fn load(path: &Path) -> Result<Glossary, EngineError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Glossary::default()),
            Err(e) => return Err(EngineError::Glossary(format!("não consegui ler {}: {e}", path.display()))),
        };
        let doc: toml::Table = toml::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| EngineError::Glossary(format!("{}: {e}", path.display())))?;
        let mut terms = Vec::new();
        if let Some(table) = doc.get("termos").and_then(|t| t.as_table()) {
            for (pt, en) in table {
                let en = en
                    .as_str()
                    .ok_or_else(|| EngineError::Glossary(format!("\"{pt}\" precisa de um texto em inglês")))?;
                terms.push((pt.clone(), en.to_string()));
            }
        }
        Ok(Glossary { terms })
    }

    /// "Gaming callouts: a, b, …" with each English term once, in file order.
    pub fn hint(&self) -> Option<String> {
        let mut seen: Vec<&str> = Vec::new();
        for (_, en) in &self.terms {
            if !seen.contains(&en.as_str()) {
                seen.push(en);
            }
        }
        (!seen.is_empty()).then(|| format!("Gaming callouts: {}", seen.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_lists_unique_english_terms_in_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("glossary.toml");
        std::fs::write(&p, "[termos]\n\"rusha\" = \"push\"\n\"rushar\" = \"push\"\n\"cura\" = \"heal\"\n").unwrap();
        let g = Glossary::load(&p).unwrap();
        assert_eq!(g.hint().as_deref(), Some("Gaming callouts: push, heal"));
    }

    #[test]
    fn empty_glossary_has_no_hint() {
        assert_eq!(Glossary::default().hint(), None);
    }

    fn glossary(terms: &[(&str, &str)]) -> Glossary {
        Glossary { terms: terms.iter().map(|(pt, en)| (pt.to_string(), en.to_string())).collect() }
    }

    #[test]
    fn save_round_trips_in_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("glossary.toml");
        std::fs::write(&p, "[termos]\n\"cura\" = \"heal\"\n").unwrap();
        let g = glossary(&[("rusha", "push"), ("vai pra base", "fall back"), ("cura", "heal")]);
        g.save(&p).unwrap();
        assert_eq!(Glossary::load(&p).unwrap(), g);
        assert!(!d.path().join("glossary.toml.tmp").exists());
    }

    #[test]
    fn empty_or_repeated_terms_are_refused() {
        let err = |g: Glossary| g.validate().unwrap_err().to_string();
        assert!(err(glossary(&[("  ", "push")])).contains("vazio"));
        assert!(err(glossary(&[("rusha", " ")])).contains("\"rusha\""));
        assert!(err(glossary(&[("Rusha", "push"), ("rusha ", "rush")])).contains("\"rusha\""));
        let many: Vec<(String, String)> = (0..101).map(|i| (format!("t{i}"), "x".to_string())).collect();
        assert!(Glossary { terms: many }.validate().is_err());
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("glossary.toml");
        assert!(glossary(&[("rusha", "")]).save(&p).is_err());
        assert!(!p.exists(), "a refused glossary writes nothing");
    }

    #[test]
    fn missing_file_saves_a_new_one() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("glossary.toml");
        let g = glossary(&[("cura", "heal")]);
        g.save(&p).unwrap();
        assert_eq!(Glossary::load(&p).unwrap(), g);
    }

    #[test]
    fn missing_file_is_empty() {
        assert_eq!(Glossary::load(Path::new("Z:/nope/glossary.toml")).unwrap(), Glossary::default());
    }
}
