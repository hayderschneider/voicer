//! Filler selection and removal; sentence cleanup and correction commands belong to the parent.
use super::{TRIGGERS, Word, gap_after, gap_before, matches_at, quoted_spans, words};

/// Recognizers differ in whether they retain hesitations. Clean before resolving corrections,
/// using the reported language when available: German "um" is a preposition.
pub(super) fn remove(text: &str, language: Option<&str>) -> String {
    if !matches!(language, Some("en" | "de") | None) {
        return text.to_string();
    }
    let w = words(text);
    // Parakeet's native backend currently returns no language label. Require two distinct
    // English markers and no German markers before removing ambiguous "um" in that case.
    // This is conservative text evidence, not a replacement for language detection.
    let english = language == Some("en") || language.is_none() && clearly_english(&w);
    let quoted = quoted_spans(text);
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for (i, word) in w.iter().enumerate() {
        let filler = ["uh", "äh", "öh"].iter().any(|prefix| {
            word.lower.strip_prefix(prefix).is_some_and(|tail| {
                tail.trim_start_matches('h').chars().all(|c| c == 'm')
            })
        }) || english
            && ["um", "erm"].iter().any(|prefix| {
                word.lower.strip_prefix(prefix).is_some_and(|tail| tail.chars().all(|c| c == 'm'))
            })
            && !(language.is_none() && word.lower == "um" && german_um(text, &w, i));
        let before = gap_before(text, &w, i);
        let after = gap_after(text, &w, i);
        // Keep acronyms, quoted words and compounds such as "uh-oh" intact.
        if !filler
            || quoted.iter().any(|&(s, e)| s <= word.start && word.end <= e)
            || !text[word.start..word.end].chars().any(char::is_lowercase)
            || before.ends_with(['"', '“', '„', '«', '‘', '-', '‐', '‑'])
            || after.starts_with(['"', '”', '»', '-', '‐', '‑'])
        {
            continue;
        }
        let start = if before.chars().all(|c| c.is_whitespace() || c == ',') {
            word.start - before.len()
        } else {
            word.start
        };
        let trailing = after.trim_start();
        let end = if trailing.starts_with(',') {
            word.end + after.len() - trailing.len() + 1
        } else {
            word.end
        };
        if let Some(last) = cuts.last_mut().filter(|last| start <= last.1) {
            last.1 = end;
        } else {
            cuts.push((start, end));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end) in cuts {
        out.push_str(&text[at..start]);
        // "Monday, um, I mean, Tuesday": keep the separator that makes the
        // following correction explicit, including after several adjacent fillers.
        if text[start..end].contains(',')
            && w.iter()
                .position(|word| word.start >= end)
                .is_some_and(|next| TRIGGERS.iter().any(|pat| matches_at(&w, next, pat)))
        {
            out.push(',');
        }
        out.push(' ');
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Without a language label, "um" before a number or a name reads as the German preposition
/// ("um 6 Uhr", "um Berlin herum"). Keeping an English filler there is the cheaper mistake.
fn german_um(text: &str, w: &[Word], i: usize) -> bool {
    let Some(next) = w.get(i + 1) else { return false };
    if super::ends_clause(gap_after(text, w, i)) {
        return false;
    }
    let first = text[next.start..].chars().next().unwrap_or(' ');
    // At a sentence start the next word is capitalized anyway ("um We are"), so only a capital
    // in mid-sentence suggests a name.
    let mid_sentence = i > 0 && !super::ends_sentence(gap_before(text, w, i));
    first.is_ascii_digit()
        || mid_sentence
            && first.is_uppercase()
            && !matches!(next.lower.as_str(), "i" | "i'm" | "i've" | "i'll" | "i'd")
}

fn clearly_english(words: &[Word]) -> bool {
    const EN: &[&str] = &[
        "i", "i'm", "i've", "i'll", "we", "we're", "you", "your", "the", "this", "these", "that",
        "those", "whether", "with", "would", "could", "should", "please", "it's", "there",
        "because",
    ];
    const DE: &[&str] = &[
        "ich", "wir", "du", "sie", "es", "ist", "sind", "der", "die", "das", "den", "dem", "des",
        "ein", "eine", "einer", "einem", "einen", "und", "oder", "nicht", "mit", "für", "von",
        "zu", "zum", "zur", "uhr",
    ];
    !words.iter().any(|word| DE.contains(&word.lower.as_str()))
        && words
            .iter()
            .map(|word| word.lower.as_str())
            .filter(|word| EN.contains(word))
            .collect::<std::collections::HashSet<_>>()
            .len()
            >= 2
}
