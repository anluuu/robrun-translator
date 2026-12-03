//! Slang glossary: "how you say it" → "how it should come out in English".
//! The English side becomes a hint (initial prompt) for Whisper.

use std::path::Path;

use crate::EngineError;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Glossary {
    pub terms: Vec<(String, String)>,
}

impl Glossary {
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

    #[test]
    fn missing_file_is_empty() {
        assert_eq!(Glossary::load(Path::new("Z:/nope/glossary.toml")).unwrap(), Glossary::default());
    }
}
