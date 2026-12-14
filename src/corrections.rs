//! Spoken corrections, resolved by fixed rules (no AI): "the app, sorry, the repository" becomes
//! "the repository", "um 5, nein, 6 Uhr" becomes "um 6 Uhr", and "scratch that" / "streich das"
//! deletes the sentence before it. Only explicit triggers count, and a correction must be about
//! as long as what it replaces, so a clarification ("the design, I mean, the colors are great")
//! is left alone. Works within one chunk: text already pasted can't be taken back.

mod fillers;
mod repetitions;

/// Inline triggers. Each must stand between commas ("…, sorry, …"): without them it is usually
/// an apology or a sentence start ("sorry for the delay").
const TRIGGERS: &[&[&str]] = &[
    &["no", "sorry"],
    &["sorry", "no"],
    &["nein", "sorry"],
    &["i", "mean"],
    &["ich", "meine"],
    &["ich", "mein"],
    &["sorry"],
    &["entschuldigung"],
    &["pardon"],
    &["nein"],
    &["no"],
    &["nee"],
];
/// Commands that delete the sentence before them.
const DELETE: &[&[&str]] = &[&["scratch", "that"], &["streich", "das"], &["strich", "das"]];
/// How far back (in words) the restart word may lie.
const MAX_BACK: usize = 10;
/// The correction may be this many words longer than what it replaces ("um 5" → "um 6 Uhr").
const SLACK: usize = 1;

pub fn apply(text: &str) -> String {
    let mut t = text.to_string();
    for _ in 0..8 {
        match delete_command(&t).or_else(|| inline(&t)) {
            Some(next) => t = next,
            None => break,
        }
    }
    tidy(&t)
}

/// Shared cleanup for every recognizer: fillers, accidental restarts, then spoken corrections.
/// `language` is an explicit cleanup choice or reported by the recognizer. Unknown language
/// stays conservative; the cleanup choice never changes recognition metadata.
pub fn clean(text: &str, language: Option<&str>) -> String {
    apply(&repetitions::remove(&fillers::remove(text, language), language))
}

struct Word {
    start: usize,
    end: usize,
    lower: String,
}

/// Protect mentioned text, including code and an unfinished quotation, in every cleanup pass.
fn quoted_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut open: Option<(char, usize)> = None;
    let mut previous = None;
    for (i, c) in text.char_indices() {
        let next = text[i + c.len_utf8()..].chars().next();
        // Apostrophes inside contractions are not quotation marks.
        if matches!(c, '\'' | '’')
            && previous.is_some_and(char::is_alphanumeric)
            && next.is_some_and(char::is_alphanumeric)
        {
            previous = Some(c);
            continue;
        }
        match open {
            None if matches!(c, '"' | '“' | '„' | '«' | '»' | '\'' | '‘' | '`') => open = Some((c, i)),
            Some((o, s)) if matches!((o, c),
                ('"', '"') | ('“', '”') | ('„', '“' | '”') | ('«', '»') | ('»', '«')
                | ('\'', '\'') | ('‘', '’') | ('`', '`')) => {
                spans.push((s, i));
                open = None;
            }
            _ => {}
        }
        previous = Some(c);
    }
    if let Some((_, s)) = open {
        spans.push((s, text.len()));
    }
    spans
}

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        let word_char = c.is_alphanumeric() || c == '\'' || c == '’';
        match (word_char && i < text.len(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push(Word { start: s, end: i, lower: text[s..i].to_lowercase().replace('’', "'") });
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// The text between word `i` and the next one (or the end).
fn gap_after<'a>(text: &'a str, w: &[Word], i: usize) -> &'a str {
    let end = w.get(i + 1).map_or(text.len(), |n| n.start);
    &text[w[i].end..end]
}

fn gap_before<'a>(text: &'a str, w: &[Word], i: usize) -> &'a str {
    let start = if i == 0 { 0 } else { w[i - 1].end };
    &text[start..w[i].start]
}

fn ends_sentence(gap: &str) -> bool {
    gap.contains(['.', '!', '?'])
}

fn ends_clause(gap: &str) -> bool {
    gap.contains(['.', '!', '?', ',', ';', ':'])
}

fn matches_at(w: &[Word], i: usize, pat: &[&str]) -> bool {
    pat.iter().enumerate().all(|(k, p)| w.get(i + k).is_some_and(|x| x.lower == *p))
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// "…, sorry, Y…": drop from the earlier occurrence of Y's first word up to the trigger.
fn inline(text: &str) -> Option<String> {
    let w = words(text);
    for i in 1..w.len() {
        for &pat in TRIGGERS {
            if !matches_at(&w, i, pat) || !gap_before(text, &w, i).contains(',') {
                continue;
            }
            let last = i + pat.len() - 1; // last word of the trigger
            let y = last + 1;
            if y >= w.len() || !gap_after(text, &w, last).contains(',') {
                continue;
            }
            if w[y].lower == w[i].lower {
                continue; // "no, no, no": emphasis, not a correction
            }
            if ends_sentence(gap_after(text, &w, last)) {
                continue; // "…, sorry. Next sentence": an apology, not a correction
            }
            // Length of the correction: up to the next clause boundary.
            let mut y_end = y;
            while y_end + 1 < w.len() && !ends_clause(gap_after(text, &w, y_end)) {
                y_end += 1;
            }
            let y_len = y_end - y + 1;
            // Where the replaced part starts.
            let anchor = if is_number(&w[y].lower) && is_number(&w[i - 1].lower) {
                Some(i - 1) // "5, nein, 6"
            } else {
                (i.saturating_sub(MAX_BACK)..i)
                    .rev()
                    .take_while(|&k| k + 1 == i || !ends_sentence(gap_after(text, &w, k)))
                    .find(|&k| w[k].lower == w[y].lower)
            };
            let Some(a) = anchor else { continue };
            let x_len = i - a;
            if y_len > x_len + SLACK {
                continue; // longer than what it would replace: a clarification
            }
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..w[a].start]);
            out.push_str(&text[w[y].start..]);
            return Some(out);
        }
    }
    None
}

/// "… sentence. Scratch that." deletes the sentence before the command; "…, streich das." in the
/// middle of a sentence deletes that sentence so far. The command must stand alone: a clause
/// boundary (or the text edge) on both sides, so "Streich das Wort" is left alone.
fn delete_command(text: &str) -> Option<String> {
    let w = words(text);
    let sentence_start = |mut k: usize| {
        while k > 0 && !ends_sentence(gap_before(text, &w, k)) {
            k -= 1;
        }
        k
    };
    for i in 0..w.len() {
        let Some(pat) = DELETE.iter().find(|p| matches_at(&w, i, p)) else { continue };
        let last = i + pat.len() - 1;
        let before_ok = i == 0 || ends_clause(gap_before(text, &w, i));
        let after_ok = last + 1 == w.len() || ends_clause(gap_after(text, &w, last));
        if !before_ok || !after_ok {
            continue;
        }
        let own_sentence = i == 0 || ends_sentence(gap_before(text, &w, i));
        let from = match (own_sentence, i) {
            (true, 0) => w[0].start,                    // nothing before it: just the command
            (true, _) => w[sentence_start(i - 1)].start, // the previous sentence
            (false, _) => w[sentence_start(i)].start,    // this sentence up to the command
        };
        let rest = w.get(last + 1).map_or(text.len(), |n| n.start);
        return Some(format!("{}{}", &text[..from], &text[rest..]));
    }
    None
}

/// Collapse doubled spaces and stray punctuation left by a cut; capitalize a sentence start.
fn tidy(text: &str) -> String {
    let mut s = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (from, to) in [(" ,", ","), (" .", "."), (",,", ","), (", .", "."), (". .", ".")] {
        while s.contains(from) {
            s = s.replace(from, to);
        }
    }
    let s = s.trim_start_matches([',', ' ', '.']).to_string();
    let mut out = String::with_capacity(s.len());
    let mut cap = true;
    for c in s.chars() {
        if cap && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            cap = false;
        } else {
            out.push(c);
            if c.is_alphanumeric() {
                cap = false;
            }
        }
        if matches!(c, '.' | '!' | '?') {
            cap = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{apply, clean};

    #[test]
    fn hesitation_spellings_are_not_limited_to_a_fixed_number_of_letters() {
        for filler in ["Uh", "uhhhhhh", "uhmmmm", "uhhhmmmm", "Ummmmmm", "ermmmm"] {
            assert_eq!(clean(&format!("{filler}, please check."), Some("en")), "Please check.");
        }
        for language in [None, Some("en"), Some("de")] {
            assert_eq!(clean("Ähhhhmmmm, uhmmmm, das ist gut.", language), "Das ist gut.");
        }
        for text in ["The umbrella is here.", "The ermine is white.", "Uh-oh, the UM account.",
            "Hmm, ah, yes.", "Wir treffen uns um sechs Uhr."] {
            assert_eq!(clean(text, Some("de")), text);
        }
    }

    #[test]
    fn short_unfinished_word_and_phrase_restarts_are_removed() {
        for (text, expected, language) in [
            ("I I think it works.", "I think it works.", "en"),
            ("I, I, I think it works.", "I think it works.", "en"),
            ("We should, we should start.", "We should start.", "en"),
            ("We should we should we should start.", "We should start.", "en"),
            ("I want to I want to start now.", "I want to start now.", "en"),
            ("Please send the, the report and and the notes.", "Please send the report and the notes.", "en"),
            ("Ich ich denke, wir sollten wir sollten anfangen.", "Ich denke, wir sollten anfangen.", "de"),
            ("Wir möchten das wir möchten das prüfen.", "Wir möchten das prüfen.", "de"),
            ("Uh, I I think we should, we should start.", "I think we should start.", "en"),
            ("I I think I think we we should, we should start.", "I think we should start.", "en"),
        ] {
            for context in [Some(language), None] {
                assert_eq!(clean(text, context), expected, "{text} / {context:?}");
                assert_eq!(clean(expected, context), expected, "cleanup must be stable");
            }
        }
    }

    #[test]
    fn repetitions_preserve_grammar_emphasis_quotations_and_sentence_boundaries() {
        for text in [
            "No, no, no, that's wrong.", "Yes, yes, please.", "It is very, very good.",
            "I really really like this.", "She had had enough.", "I know that that works.",
            "Ich weiß, dass das das Problem ist.", "I. I think it works.",
            "We should start. We should start.", "We should start, we should start now.",
            "The THE report is ready.", "The-the report is ready.", "I-I think it works.",
            "Write \"I I think we should we should start\".",
            "Write 'please I I think um now'.", "Write ‘please we should we should um start’.",
            "Write `I I think um now`.", "Write \"I I think um now", "I I.",
            "We should, we should.", "Read SECTION SECTION carefully.",
        ] {
            assert_eq!(clean(text, None), text, "changed: {text}");
        }
        assert_eq!(clean("I I think it works.", Some("fr")), "I I think it works.");
        assert_eq!(clean("I'm I'm sure we'll we'll finish.", Some("en")), "I'm sure we'll finish.");
        assert_eq!(clean("I’m I’m sure we’ll we’ll finish.", Some("en")), "I’m sure we’ll finish.");
    }

    #[test]
    fn fillers_are_removed_before_spoken_corrections() {
        assert_eq!(clean("Um, can you uh remove the um fillers?", Some("en")),
                   "Can you remove the fillers?");
        assert_eq!(clean("I, um, uh, think it works.", Some("en")), "I think it works.");
        assert_eq!(clean("Um. Uh, ähm.", Some("en")), "");
        assert_eq!(clean("We meet on Monday, um, I mean, on Tuesday.", Some("en")),
                   "We meet on Tuesday.");
        assert_eq!(clean("We meet on Monday, um, uh, I mean, on Tuesday.", Some("en")),
                   "We meet on Tuesday.");
        assert_eq!(clean("Das kostet 5, ähm, nein, 6 Euro.", Some("de")), "Das kostet 6 Euro.");
        assert_eq!(clean("Ähm, wir treffen uns um 5, nein, um 6 Uhr.", Some("de")),
                   "Wir treffen uns um 6 Uhr.");
        assert_eq!(clean("Das ist äh wirklich öhm gut.", Some("de")), "Das ist wirklich gut.");
        assert_eq!(clean("It works, um.", Some("en")), "It works.");
    }

    #[test]
    fn filler_cleanup_preserves_meaningful_words_and_quoted_fillers() {
        for (text, lang) in [
            ("Wir treffen uns um sechs Uhr.", Some("de")),
            ("Es geht um die Arme und um den Umbau.", Some("de")),
            ("The arms of the chair are comfortable.", Some("en")),
            ("The umbrella is here. Ah, hmm, yes.", Some("en")),
            ("Say \"um\" or 'uh' or “ähm”.", Some("en")),
            ("Uh-oh, the UM account is locked.", Some("en")),
            ("Un um reste ici.", Some("fr")),
            ("Please write \"the word um in a sentence\".", Some("en")),
            ("Er schrieb „das Wort äh im Satz“ hin.", Some("de")),
            ("She typed “so uh what now” and left.", Some("en")),
            ("Write \"um uh, the unclosed quote", Some("en")),
            ("I walked the route um Berlin herum.", None),
            ("I think the meeting is um 6 Uhr.", None),
        ] {
            assert_eq!(clean(text, lang), text, "changed: {text}");
        }
    }

    #[test]
    fn fillers_outside_quotes_and_before_ordinary_words_are_still_removed() {
        assert_eq!(clean("Um, write \"the word um\" uh now.", Some("en")),
                   "Write \"the word um\" now.");
        assert_eq!(clean("I think um I would like that with the app.", None),
                   "I think I would like that with the app.");
        assert_eq!(clean("I walked the route um, Berlin was nice.", None),
                   "I walked the route Berlin was nice.");
        assert_eq!(clean("This is the first. um We are testing that.", None),
                   "This is the first. We are testing that.");
    }

    #[test]
    fn native_parakeet_without_a_language_label_cleans_fillers_conservatively() {
        assert_eq!(clean("Okay, let me uh quickly um check that out. So I wanna see whether um these ums are detected accurately.", None),
                   "Okay, let me quickly check that out. So I wanna see whether these ums are detected accurately.");
        assert_eq!(clean("Uh, um, the app that I use works.", None), "The app that I use works.");
        assert_eq!(clean("Ähm, wir treffen uns um sechs Uhr.", None), "Wir treffen uns um sechs Uhr.");
        assert_eq!(clean("Ähm, um Berlin herum.", None), "Um Berlin herum.");
        assert_eq!(clean("Um, okay.", None), "Um, okay.");
        assert_eq!(clean("The meeting ist um sechs Uhr.", None), "The meeting ist um sechs Uhr.");
        assert_eq!(clean("Uh, ähm.", None), "");
    }

    #[test]
    fn corrections_with_restarted_phrases_and_numbers() {
        // Replace a multi-word phrase without losing the question around it.
        assert_eq!(
            apply("Could you compare the results with the chart from our last report, sorry, the table from our latest report?"),
            "Could you compare the results with the table from our latest report?"
        );
        assert_eq!(apply("We meet on Monday, I mean, on Tuesday."), "We meet on Tuesday.");
        assert_eq!(apply("Wir treffen uns um 5, nein, um 6 Uhr."), "Wir treffen uns um 6 Uhr.");
        assert_eq!(apply("Das kostet 5, nein, 6 Euro."), "Das kostet 6 Euro.");
        assert_eq!(apply("Ich wohne in Berlin, sorry, in Hamburg."), "Ich wohne in Hamburg.");
        assert_eq!(
            apply("Schick es an Anna, ich meine, an Lena."),
            "Schick es an Lena."
        );
    }

    #[test]
    fn scratch_that() {
        assert_eq!(apply("Ship it today. Scratch that. Ship it tomorrow."), "Ship it tomorrow.");
        assert_eq!(apply("Das ist gut. Das ist schlecht, streich das. Das ist super."), "Das ist gut. Das ist super.");
        assert_eq!(apply("Streich das."), "");
    }

    #[test]
    fn clarifications_and_normal_speech_stay() {
        for s in [
            "I like the design, I mean, the colors are great.",
            "I mean, for now a short walk is fine.",
            "I mean the blue folder on the top shelf.",
            "Sorry, I'm late.",
            "Ich meine, das passt so.",
            "Nein, das machen wir nicht.",
            "No, no, no, that's wrong.",
            "That's the plan, sorry. The next point is pricing.",
            "Streich das Wort aus dem Text.",
            "I'm sorry for the delay, the report is ready.",
            "Is it ready, no?",
            "Thanks for the help, sorry for the delay.",
            "Ja, nein, vielleicht.",
        ] {
            assert_eq!(apply(s), s, "changed: {s}");
        }
    }
}
