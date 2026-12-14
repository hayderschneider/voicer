//! Shared recognition output and engine-independent text normalization.
//! Audio capture and backend selection stay in the worker; dictation text has one contract.

/// Safe, single-line recognition text and the language actually reported by the engine.
/// An absent language is not an English/German guess derived from the words.
#[derive(Debug, Default)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
}

impl Transcript {
    /// Normalize backend output once at the boundary. Native Parakeet can report no language.
    pub fn new(text: &str, language: &str) -> Self {
        Self {
            text: collapse_loops(&sanitize(text)),
            language: if language.trim().is_empty() {
                None
            } else {
                Some(language.to_string())
            },
        }
    }
}

/// A word or phrase repeated this many times in a row is a Whisper loop, not speech.
/// "no, no, no, no, no" (5) survives. Threshold and approach from voicebox (MIT,
/// github.com/jamiepine/voicebox, backend/services/refinement.py).
const LOOP_MIN_RUN: usize = 6;
/// Longest repeating unit the phrase pass looks for; covers every observed Whisper loop
/// phrase ("Vielen Dank fürs Zuschauen.", "Thanks for watching!").
const LOOP_MAX_UNIT_CHARS: usize = 60;

/// Collapse Whisper's repetition loops ("URL URL URL…", "thanks for watching thanks for
/// watching…"), which it produces when audio trails off. Unlike voicebox, one copy is kept:
/// a loop usually starts from something that was really said once.
fn collapse_loops(text: &str) -> String {
    collapse_phrase_runs(&collapse_word_runs(text))
}

/// Pass 1: the same word `LOOP_MIN_RUN`+ times, ignoring case and surrounding punctuation.
fn collapse_word_runs(text: &str) -> String {
    let key = |w: &str| {
        w.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let k = key(words[i]);
        let mut j = i + 1;
        if !k.is_empty() {
            while j < words.len() && key(words[j]) == k {
                j += 1;
            }
        }
        if j - i >= LOOP_MIN_RUN {
            out.push(words[i]);
        } else {
            out.extend(&words[i..j]);
        }
        i = j;
    }
    out.join(" ")
}

/// Pass 2: any 2–60 character unit repeated `LOOP_MIN_RUN`+ times back to back. Catches phrase
/// loops (no two neighbouring words are equal) and loops without spaces. The unit must contain
/// a letter, so long numbers ("1000000000000") and punctuation runs are left alone.
fn collapse_phrase_runs(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    while i < c.len() {
        let run = (2..=LOOP_MAX_UNIT_CHARS)
            .take_while(|len| i + len * LOOP_MIN_RUN <= c.len())
            .find_map(|len| {
                let unit = &c[i..i + len];
                if !unit.iter().any(|ch| ch.is_alphabetic()) {
                    return None;
                }
                let reps = c[i..]
                    .chunks_exact(len)
                    .take_while(|ch| *ch == unit)
                    .count();
                (reps >= LOOP_MIN_RUN).then_some((len, reps))
            });
        match run {
            Some((len, reps)) => {
                out.extend(&c[i..i + len]);
                i += len * reps;
                // A loop at the very end lacks the trailing space of the unit ("x. x. x.").
                let bare = c[i - len..i]
                    .iter()
                    .rposition(|ch| !ch.is_whitespace())
                    .map_or(0, |p| p + 1);
                if bare < len && c[i..].starts_with(&c[i - len..i - len + bare]) {
                    i += bare;
                }
                changed = true;
            }
            None => {
                out.push(c[i]);
                i += 1;
            }
        }
    }
    if changed {
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        out
    }
}

/// Replace control characters (newlines, tabs, escapes) with spaces and collapse whitespace, so a
/// pasted transcript can never press Enter in a terminal or inject terminal escape sequences.
pub(crate) fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_output_has_safe_text_and_optional_reported_language() {
        let english = Transcript::new("Please\ncheck URL URL URL URL URL URL", "en");
        assert_eq!(english.text, "Please check URL");
        assert_eq!(english.language.as_deref(), Some("en"));
        let unknown = Transcript::new("Ähm, um sechs Uhr.", "");
        assert_eq!(unknown.text, "Ähm, um sechs Uhr.");
        assert_eq!(unknown.language, None);
    }

    #[test]
    fn sanitize_strips_control_chars() {
        assert_eq!(sanitize("rm -rf x\n"), "rm -rf x");
        assert_eq!(sanitize("a\r\nb\tc\u{1b}[2Jd"), "a b c [2Jd");
        assert_eq!(sanitize("Viele  Grüße"), "Viele Grüße");
    }

    #[test]
    fn word_loops_collapse_to_one() {
        assert_eq!(
            collapse_loops("open the URL URL URL URL URL URL URL"),
            "open the URL"
        );
        assert_eq!(collapse_loops("ja, ja, ja, ja, ja, ja. Gut."), "ja, Gut.");
        // Real repetition stays.
        assert_eq!(collapse_loops("no, no, no, no, no"), "no, no, no, no, no");
        assert_eq!(collapse_loops("yeah yeah yeah"), "yeah yeah yeah");
    }

    #[test]
    fn phrase_loops_collapse_to_one() {
        let loop6 = "Thanks for watching! ".repeat(6);
        assert_eq!(
            collapse_loops(&format!("See you. {loop6}")),
            "See you. Thanks for watching!"
        );
        let de = "Vielen Dank fürs Zuschauen. ".repeat(9);
        assert_eq!(collapse_loops(de.trim()), "Vielen Dank fürs Zuschauen.");
        assert_eq!(collapse_loops(&"谢谢观看".repeat(7)), "谢谢观看");
    }

    #[test]
    fn non_loops_unchanged() {
        for s in [
            "Viele Grüße, bis morgen.",
            "Das kostet 1000000000000 Euro.",
            "Wait...... what?",
            "hmmmmmmmm, wooooooow",
            "Thanks for watching! Thanks for watching! Thanks for watching!",
            "",
        ] {
            assert_eq!(collapse_loops(s), s);
        }
    }
}
