//! Remove short, unfinished restarts, not arbitrary repeated content or emphasis.
use super::{Word, gap_after, gap_before, quoted_spans, words};

const MAX_WORDS: usize = 4;

pub(super) fn remove(text: &str, language: Option<&str>) -> String {
    if !matches!(language, Some("en" | "de") | None) {
        return text.to_string();
    }
    let mut out = text.to_string();
    loop {
        let next = remove_restarts(&out, language);
        // Each successful pass deletes words. Another pass resolves overlapping starts such
        // as "I I think I think", without a rule that deletes arbitrary repeated content.
        if next.len() == out.len() {
            return out;
        }
        out = next;
    }
}

fn remove_restarts(text: &str, language: Option<&str>) -> String {
    let w = words(text);
    let quoted = quoted_spans(text);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut i = 0;
    while i < w.len() {
        let restart = (1..=MAX_WORDS).find_map(|len| {
            if i + len * 2 > w.len() || !unfinished(&w[i..i + len], language) {
                return None;
            }
            let mut end = i + len;
            while end + len <= w.len()
                && (0..len).all(|k| w[i + k].lower == w[end + k].lower)
                && (end..end + len).all(|k| separator(gap_before(text, &w, k)))
            {
                end += len;
            }
            // A restart needs a continuation: "we should, we should start". Preserve whole
            // repeated utterances, sentence boundaries, quoted text, compounds and acronyms.
            if end < i + len * 2
                || end == w.len()
                || !gap_after(text, &w, end - 1)
                    .chars()
                    .all(char::is_whitespace)
                || !(i + 1..i + len).all(|k| separator(gap_before(text, &w, k)))
                || (i..end).any(|k| {
                    let original = &text[w[k].start..w[k].end];
                    w[k].lower != "i" && !original.chars().any(char::is_lowercase)
                })
                || quoted
                    .iter()
                    .any(|&(s, e)| s < w[end - 1].end && w[i].start < e)
                || gap_before(text, &w, i).ends_with(['-', '‐', '‑'])
            {
                return None;
            }
            Some((end - len, end))
        });
        if let Some((keep, end)) = restart {
            out.push_str(&text[at..w[i].start]);
            at = w[keep].start;
            i = end;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[at..]);
    out
}

fn separator(gap: &str) -> bool {
    !gap.is_empty() && gap.chars().all(|c| c.is_whitespace() || c == ',')
}

/// Whitelists intentionally exclude ambiguous "that that", German "das das", grammatical
/// "had had", names and intensifiers such as "very very". Phrases must start with a subject
/// and end with a word that suggests an unfinished thought, rather than a complete sentence.
fn unfinished(unit: &[Word], language: Option<&str>) -> bool {
    let first = unit[0].lower.as_str();
    let last = unit.last().unwrap().lower.as_str();
    let subject = |s| matches!(s, "i" | "we" | "you" | "he" | "she" | "it" | "they");
    let en_subject = subject(first)
        || first.split_once('\'').is_some_and(|(base, suffix)| {
            subject(base) && matches!(suffix, "m" | "re" | "ve" | "ll" | "d" | "s")
        });
    let de_subject = matches!(first, "ich" | "wir" | "du" | "er" | "sie" | "es" | "ihr");
    let en = if unit.len() == 1 {
        en_subject
            || matches!(
                first,
                "a" | "an"
                    | "the"
                    | "and"
                    | "or"
                    | "but"
                    | "to"
                    | "of"
                    | "in"
                    | "on"
                    | "for"
                    | "with"
                    | "from"
                    | "at"
                    | "by"
            )
    } else {
        en_subject
            && matches!(
                last,
                "am" | "is"
                    | "are"
                    | "was"
                    | "were"
                    | "have"
                    | "has"
                    | "had"
                    | "do"
                    | "does"
                    | "did"
                    | "will"
                    | "would"
                    | "can"
                    | "could"
                    | "should"
                    | "may"
                    | "might"
                    | "must"
                    | "want"
                    | "need"
                    | "think"
                    | "to"
                    | "the"
                    | "a"
                    | "an"
            )
    };
    let de = if unit.len() == 1 {
        de_subject
            || matches!(
                first,
                "und" | "oder" | "aber" | "zu" | "mit" | "von" | "für"
            )
    } else {
        de_subject
            && matches!(
                last,
                "bin"
                    | "bist"
                    | "ist"
                    | "sind"
                    | "seid"
                    | "war"
                    | "waren"
                    | "habe"
                    | "hast"
                    | "hat"
                    | "haben"
                    | "hatte"
                    | "hatten"
                    | "werde"
                    | "werden"
                    | "würde"
                    | "würden"
                    | "kann"
                    | "können"
                    | "könnte"
                    | "könnten"
                    | "soll"
                    | "sollten"
                    | "muss"
                    | "müssen"
                    | "möchte"
                    | "möchten"
                    | "will"
                    | "wollen"
                    | "denke"
                    | "denken"
                    | "zu"
                    | "der"
                    | "die"
                    | "das"
                    | "ein"
                    | "eine"
            )
    };
    match language {
        Some("en") => en,
        Some("de") => de,
        None => en || de,
        _ => false,
    }
}
