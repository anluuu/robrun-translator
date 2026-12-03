//! Text rules: how the English text is split for speaking, and what is never sent.

use serde::Serialize;

const MIN_WORDS_PER_CHUNK: usize = 3;
/// A first chunk longer than this, with no punctuation, is cut so speech can start early.
const MAX_FIRST_CHUNK_WORDS: usize = 12;
const FIRST_CHUNK_CUT_WORDS: usize = 8;
/// A short opening piece is not merged forward if the first chunk would reach this many words.
const LONG_FIRST_CHUNK_WORDS: usize = 10;

/// Splits after `. ! ? ; ,` (when followed by a space), merging pieces under 3 words into the
/// next one (or the previous one, if last). A first chunk over 12 words is cut after word 8.
pub fn split_chunks(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.trim().chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        current.push(c);
        if ".!?;,".contains(c) && chars.get(i + 1).is_some_and(|n| n.is_whitespace()) {
            pieces.push(current.trim().to_string());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        pieces.push(current.trim().to_string());
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut pending = String::new();
    for piece in pieces {
        // A short opening ("Be careful,") is spoken alone when merging it would make a long first
        // chunk: speech starts sooner and the rest is synthesized while it plays.
        if chunks.is_empty()
            && !pending.is_empty()
            && pending.split_whitespace().count() + piece.split_whitespace().count() >= LONG_FIRST_CHUNK_WORDS
        {
            chunks.push(std::mem::take(&mut pending));
        }
        let joined = format!("{pending} {piece}").trim().to_string();
        if joined.split_whitespace().count() < MIN_WORDS_PER_CHUNK {
            pending = joined;
        } else {
            chunks.push(joined);
            pending.clear();
        }
    }
    if !pending.is_empty() {
        match chunks.last_mut() {
            Some(last) => *last = format!("{last} {pending}"),
            None => chunks.push(pending),
        }
    }

    if let Some(first) = chunks.first() {
        let words: Vec<&str> = first.split_whitespace().collect();
        if words.len() > MAX_FIRST_CHUNK_WORDS {
            let head = words[..FIRST_CHUNK_CUT_WORDS].join(" ");
            let tail = words[FIRST_CHUNK_CUT_WORDS..].join(" ");
            chunks.splice(0..1, [head, tail]);
        }
    }
    chunks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DiscardReason {
    TooShort,
    Empty,
    Hallucination,
    NoSpeech,
}

impl DiscardReason {
    pub fn label_pt(&self) -> &'static str {
        match self {
            DiscardReason::TooShort => "fala curta demais",
            DiscardReason::Empty => "nada para enviar",
            DiscardReason::Hallucination => "ruído",
            DiscardReason::NoSpeech => "sem fala",
        }
    }
}

/// Phrases Whisper invents on silence or noise (same lists as the Python version).
const ALWAYS_DISCARD: &[&str] = &[
    "thanks for watching",
    "thank you for watching",
    "subtitles by the amaraorg community",
    "legendas pela comunidade amaraorg",
    "obrigado por assistir",
];
const SUSPICIOUS: &[&str] = &["thank you", "thanks", "obrigado", "you", "bye", "tchau"];
const SUSPICIOUS_NO_SPEECH_PROB: f32 = 0.3;

fn normalize(text: &str) -> String {
    let kept: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '_')
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why a recognized text must not be spoken in the game, if it must not.
pub fn discard_reason(text: &str, no_speech_prob: f32, threshold: f32) -> Option<DiscardReason> {
    let norm = normalize(text);
    if norm.is_empty() {
        return Some(DiscardReason::Empty);
    }
    if ALWAYS_DISCARD.contains(&norm.as_str()) {
        return Some(DiscardReason::Hallucination);
    }
    if SUSPICIOUS.contains(&norm.as_str()) && no_speech_prob >= SUSPICIOUS_NO_SPEECH_PROB {
        return Some(DiscardReason::Hallucination);
    }
    if no_speech_prob >= threshold {
        return Some(DiscardReason::NoSpeech);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_after_punctuation_and_merges_short_pieces() {
        assert_eq!(
            split_chunks("He's low on health, let's push now on the right"),
            vec!["He's low on health,", "let's push now on the right"]
        );
        assert_eq!(split_chunks("Go, go, go!"), vec!["Go, go, go!"]);
    }

    #[test]
    fn short_last_piece_joins_the_previous_chunk() {
        assert_eq!(split_chunks("There are two of them, careful."), vec!["There are two of them, careful."]);
    }

    #[test]
    fn long_unpunctuated_first_chunk_is_cut_near_eight_words() {
        let t = "careful there are two guys hiding behind the big box wait for me to arrive";
        let c = split_chunks(t);
        assert_eq!(c[0].split_whitespace().count(), 8);
        assert_eq!(c.join(" "), t);
    }

    #[test]
    fn short_opening_stands_alone_when_merging_would_make_a_long_first_chunk() {
        let t = "Be careful, there are two guys hiding behind the big box, wait for me to arrive and we'll go in together.";
        assert_eq!(
            split_chunks(t),
            vec![
                "Be careful,",
                "there are two guys hiding behind the big box,",
                "wait for me to arrive and we'll go in together."
            ]
        );
    }

    #[test]
    fn short_opening_still_merges_into_a_short_first_chunk() {
        assert_eq!(split_chunks("Careful, two behind the wall."), vec!["Careful, two behind the wall."]);
    }

    #[test]
    fn short_pieces_later_in_the_sentence_still_merge() {
        assert_eq!(
            split_chunks("There are two guys behind the box, okay, wait for me to arrive before going in."),
            vec!["There are two guys behind the box,", "okay, wait for me to arrive before going in."]
        );
    }

    #[test]
    fn twelve_words_are_not_cut() {
        let t = "one two three four five six seven eight nine ten eleven twelve";
        assert_eq!(split_chunks(t), vec![t]);
    }

    #[test]
    fn empty_text_has_no_chunks() {
        assert!(split_chunks("   ").is_empty());
    }

    #[test]
    fn hallucinations_and_silence_are_discarded() {
        assert_eq!(discard_reason("Thanks for watching!", 0.0, 0.6), Some(DiscardReason::Hallucination));
        assert_eq!(discard_reason("Thank you.", 0.35, 0.6), Some(DiscardReason::Hallucination));
        assert_eq!(discard_reason("Thank you.", 0.1, 0.6), None);
        assert_eq!(discard_reason("  ...  ", 0.0, 0.6), Some(DiscardReason::Empty));
        assert_eq!(discard_reason("push left", 0.7, 0.6), Some(DiscardReason::NoSpeech));
        assert_eq!(discard_reason("push left", 0.1, 0.6), None);
    }

    #[test]
    fn labels_are_portuguese() {
        assert_eq!(DiscardReason::TooShort.label_pt(), "fala curta demais");
        assert_eq!(DiscardReason::Hallucination.label_pt(), "ruído");
    }
}
