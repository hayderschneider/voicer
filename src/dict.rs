//! Personal dictionary: `~/.config/voicer/dictionary.txt`, edited from the top-bar menu.
//!
//! One entry per line:
//!   `Cloud Code => Claude Code`   replace (whole words, any case) after every dictation
//!   `Sophie`                      a word to know: only passed to Whisper as a spelling hint
//!
//! The file is re-read when it changes, so edits apply to the next dictation without a restart.
use std::path::PathBuf;
use std::time::SystemTime;

/// Whisper's prompt window is ~224 tokens; keep the hint well inside it.
const PROMPT_MAX_CHARS: usize = 600;

const TEMPLATE: &str = "\
# voicer dictionary: fixes words Whisper gets wrong, applied after every dictation.
# One entry per line. Saved changes apply to the next dictation, no restart needed.
#
#   Cloud Code => Claude Code     replace it (whole words, any case)
#   Sophie                        just a word to know: helps Whisper spell it
#
";

pub struct Dictionary {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    /// (pattern as lowercase words, replacement), longest pattern first.
    replace: Vec<(Vec<String>, String)>,
    /// Spelling hint for Whisper: every replacement and word-to-know, comma-separated.
    hint: String,
}

pub fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("voicer/dictionary.txt"))
}

/// The dictionary path, with a commented template written first if the file doesn't exist.
pub fn ensure_file() -> Result<PathBuf, String> {
    let p = path().ok_or("no config dir")?;
    if !p.exists() {
        crate::private_files::create_dictionary(&p, TEMPLATE)
            .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(p)
}

impl Dictionary {
    pub fn new() -> Self {
        let mut d = Self::parse("");
        d.path = path();
        d.reload_if_changed();
        d
    }

    /// Re-read the file if it changed since the last read (cheap: one stat per dictation).
    pub fn reload_if_changed(&mut self) {
        let Some(p) = self.path.clone() else { return };
        let modified = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        if modified == self.modified {
            return;
        }
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        let fresh = Self::parse(&text);
        self.replace = fresh.replace;
        self.hint = fresh.hint;
        self.modified = modified;
        if modified.is_some() {
            eprintln!("dictionary: {} replacements", self.replace.len());
        }
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut replace = Vec::new();
        let mut hint: Vec<String> = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (from, to) = match line.split_once("=>") {
                Some((f, t)) => (Some(f.trim()), t.trim()),
                None => (None, line),
            };
            let to = crate::transcript::sanitize(to);
            if to.is_empty() {
                continue;
            }
            if let Some(words) = from.map(words_of).filter(|w| !w.is_empty()) {
                replace.push((words, to.clone()));
            }
            if !hint.contains(&to) {
                hint.push(to);
            }
        }
        replace.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        let mut joined = String::new();
        for h in hint {
            if joined.len() + h.len() + 2 > PROMPT_MAX_CHARS {
                break;
            }
            if !joined.is_empty() {
                joined.push_str(", ");
            }
            joined.push_str(&h);
        }
        Self { path: None, modified: None, replace, hint: joined }
    }

    /// Whisper's initial prompt: the configured prompt plus the dictionary's spelling hint.
    pub fn prompt(&self, base: &str) -> String {
        match (base.trim(), self.hint.as_str()) {
            (b, "") => b.to_string(),
            ("", h) => h.to_string(),
            (b, h) => format!("{b} {h}"),
        }
    }

    /// Apply every replacement, whole words only, ignoring case; longer patterns win.
    pub fn apply(&self, text: &str) -> String {
        if self.replace.is_empty() {
            return text.to_string();
        }
        let spans = word_spans(text);
        let lower: Vec<String> = spans.iter().map(|&(a, b)| text[a..b].to_lowercase()).collect();
        let mut out = String::with_capacity(text.len());
        let (mut i, mut copied) = (0, 0);
        while i < spans.len() {
            let hit = self.replace.iter().find(|(pat, _)| {
                lower.len() - i >= pat.len() && lower[i..i + pat.len()] == pat[..]
            });
            match hit {
                Some((pat, to)) => {
                    out.push_str(&text[copied..spans[i].0]);
                    out.push_str(to);
                    copied = spans[i + pat.len() - 1].1;
                    i += pat.len();
                }
                None => i += 1,
            }
        }
        out.push_str(&text[copied..]);
        out
    }
}

/// Longest wrong or corrected phrase that becomes a dictionary proposal, in words.
const FIX_MAX_WORDS: usize = 3;
/// Proposals offered from one correction at most.
const FIX_MAX_PROPOSALS: usize = 5;
/// Longer texts aren't diffed (the word alignment is quadratic).
const FIX_MAX_TOKENS: usize = 2000;

/// Proposals for a correction that may start from either the pasted text or the text as spoken
/// ("Use as spoken" in the dialog). Cleanup differences such as "Write" vs "Um, write" are not
/// word fixes, so the base that explains the edit with fewer proposals wins.
pub fn proposals_from_either(pasted: &str, spoken: &str, corrected: &str, known: &Dictionary) -> Vec<(String, String)> {
    let from_pasted = proposals(pasted, corrected, known);
    if spoken == pasted || from_pasted.is_empty() {
        return from_pasted;
    }
    let from_spoken = proposals(spoken, corrected, known);
    if from_spoken.len() < from_pasted.len() { from_spoken } else { from_pasted }
}

/// Dictionary entries suggested by a manual correction of a dictation: every place where up to
/// `FIX_MAX_WORDS` words were replaced by up to `FIX_MAX_WORDS` other words. Insertions,
/// deletions, punctuation-only changes and entries the dictionary already has are left out.
pub fn proposals(original: &str, corrected: &str, known: &Dictionary) -> Vec<(String, String)> {
    let a: Vec<&str> = original.split_whitespace().collect();
    let b: Vec<&str> = corrected.split_whitespace().collect();
    if a.len() > FIX_MAX_TOKENS || b.len() > FIX_MAX_TOKENS {
        return Vec::new();
    }
    // Compare words without surrounding punctuation, but with case: "github" -> "GitHub" counts.
    let key = |w: &str| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (ka, kb): (Vec<String>, Vec<String>) =
        (a.iter().map(|w| key(w)).collect(), b.iter().map(|w| key(w)).collect());
    // LCS table: lcs[i][j] = common words of a[i..] and b[j..].
    let w = b.len() + 1;
    let mut lcs = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * w + j] = if ka[i] == kb[j] {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut del, mut ins) = (Vec::new(), Vec::new());
    let mut flush = |del: &mut Vec<&str>, ins: &mut Vec<&str>| {
        if !del.is_empty() && !ins.is_empty() && del.len() <= FIX_MAX_WORDS && ins.len() <= FIX_MAX_WORDS
        {
            let edge = |ws: &[&str]| {
                crate::transcript::sanitize(ws.join(" ").trim_matches(|c: char| !c.is_alphanumeric()))
            };
            let (from, to) = (edge(del), edge(ins));
            let known_already = known
                .replace
                .iter()
                .any(|(pat, t)| *pat == words_of(&from) && *t == to);
            if !from.is_empty() && !to.is_empty() && from != to && !from.contains("=>")
                && !to.contains("=>") && !known_already && !out.contains(&(from.clone(), to.clone()))
            {
                out.push((from, to));
            }
        }
        del.clear();
        ins.clear();
    };
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && ka[i] == kb[j] {
            flush(&mut del, &mut ins);
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || lcs[i * w + j + 1] >= lcs[(i + 1) * w + j]) {
            ins.push(b[j]);
            j += 1;
        } else {
            del.push(a[i]);
            i += 1;
        }
    }
    flush(&mut del, &mut ins);
    out.truncate(FIX_MAX_PROPOSALS);
    out
}

/// Append confirmed `wrong => right` entries to the dictionary file (skipping exact duplicates).
/// Returns how many lines were added. The running daemon picks them up on the next dictation.
pub fn remember(entries: &[(String, String)]) -> Result<usize, String> {
    save_entries(entries, &[])
}

/// Spelling hints help recognition without replacing legitimate words such as "cloud".
pub fn remember_choices(words: &[String], replacements: &[(String, String)]) -> Result<usize, String> {
    save_entries(replacements, words)
}

fn save_entries(entries: &[(String, String)], words: &[String]) -> Result<usize, String> {
    let p = ensure_file()?;
    let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let (text, added) = add_entries(text, entries, words);
    if added > 0 {
        crate::private_files::write(&p, &text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(added)
}

fn add_entries(mut text: String, entries: &[(String, String)], words: &[String]) -> (String, usize) {
    let mut added = 0;
    let mut lines = Vec::new();
    for (from, to) in entries {
        let (from, to) = (crate::transcript::sanitize(from), crate::transcript::sanitize(to));
        if from.is_empty() || to.is_empty() || from.contains("=>") || to.contains("=>") || from.starts_with('#') {
            continue;
        }
        lines.push(format!("{from} => {to}"));
    }
    for word in words {
        let word = crate::transcript::sanitize(word);
        if !word.is_empty() && !word.starts_with('#') && !word.contains("=>") {
            lines.push(word);
        }
    }
    for line in lines {
        if text.lines().any(|l| l.trim() == line) {
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
        text.push('\n');
        added += 1;
    }
    (text, added)
}

/// Byte ranges of the words in `text`: runs of letters and digits.
fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                spans.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        spans.push((s, text.len()));
    }
    spans
}

fn words_of(s: &str) -> Vec<String> {
    word_spans(s).into_iter().map(|(a, b)| s[a..b].to_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_hints_do_not_force_replacements_and_choices_are_deduplicated() {
        let (text, count) = add_entries(String::new(),
            &[("Cloud Code".into(), "Claude Code".into())],
            &["Claude".into(), "Claude".into()]);
        assert_eq!(count, 2);
        let d = Dictionary::parse(&text);
        assert!(d.prompt("").contains("Claude"));
        assert_eq!(d.apply("Cloud hosting and Cloud Code"), "Cloud hosting and Claude Code");
        let (again, count) = add_entries(text.clone(),
            &[("Cloud Code".into(), "Claude Code".into())], &["Claude".into()]);
        assert_eq!(count, 0);
        assert_eq!(again, text);
    }

    #[test]
    fn remembered_choices_cannot_inject_dictionary_lines() {
        let (text, count) = add_entries(String::new(),
            &[("Cloud".into(), "Claude => other".into())],
            &["#comment".into(), "Cloud => Claude".into(), "Claude\nNewWord".into()]);
        assert_eq!(count, 1);
        assert_eq!(text, "Claude NewWord\n");
    }

    const SAMPLE: &str = "\
# comment
Cloud Code => Claude Code
cloud => Claude
Sofie => Sophie
Hamburg
voicer
";

    #[test]
    fn replaces_whole_words_any_case() {
        let d = Dictionary::parse(SAMPLE);
        assert_eq!(d.apply("Open cloud code, please."), "Open Claude Code, please.");
        assert_eq!(d.apply("Ask the CLOUD."), "Ask the Claude.");
        assert_eq!(d.apply("Hallo Sofie!"), "Hallo Sophie!");
        // Not inside other words.
        assert_eq!(d.apply("Cloudflare und Sofies"), "Cloudflare und Sofies");
        assert_eq!(d.apply(""), "");
    }

    #[test]
    fn longer_pattern_wins() {
        let d = Dictionary::parse(SAMPLE);
        assert_eq!(d.apply("cloud code and cloud"), "Claude Code and Claude");
    }

    #[test]
    fn hint_lists_targets_and_words() {
        let d = Dictionary::parse(SAMPLE);
        assert_eq!(d.prompt(""), "Claude Code, Claude, Sophie, Hamburg, voicer");
        assert_eq!(d.prompt("Produkt:"), "Produkt: Claude Code, Claude, Sophie, Hamburg, voicer");
        assert_eq!(Dictionary::parse("").prompt("x"), "x");
    }

    #[test]
    fn proposals_ignore_cleanup_when_the_edit_starts_from_the_spoken_text() {
        let d = Dictionary::new();
        let pasted = "Write the note with Cloud.";
        let spoken = "Um, write the note with Cloud.";
        assert_eq!(proposals_from_either(pasted, spoken, "Um, write the note with Claude.", &d),
                   [("Cloud".to_string(), "Claude".to_string())]);
        assert_eq!(proposals_from_either(pasted, spoken, "Write the note with Claude.", &d),
                   [("Cloud".to_string(), "Claude".to_string())]);
        assert!(proposals_from_either(pasted, spoken, spoken, &d).is_empty());
    }

    #[test]
    fn proposals_from_a_correction() {
        let d = Dictionary::parse("Cloud Code => Claude Code");
        let p = |a, b| proposals(a, b, &d);
        assert_eq!(p("Hallo Sofie, wie geht's?", "Hallo Sophie, wie geht's?"), [("Sofie".into(), "Sophie".into())]);
        // Multi-word and case-only fixes.
        assert_eq!(p("open the git hub page", "open the GitHub page"), [("git hub".into(), "GitHub".into())]);
        assert_eq!(p("ask voicer", "ask Voicer"), [("voicer".into(), "Voicer".into())]);
        // Already known, punctuation only, pure insertion or deletion: nothing to learn.
        assert!(p("open cloud code", "open Claude Code").is_empty());
        assert!(p("Hallo Anna", "Hallo, Anna!").is_empty());
        assert!(p("see you", "see you tomorrow").is_empty());
        assert!(p("see you tomorrow", "see you").is_empty());
        // A rewritten sentence is not a spelling fix.
        assert!(p("we should ship it today", "let us release everything next week").is_empty());
    }

    #[test]
    fn replacements_cannot_inject_control_chars() {
        let d = Dictionary::parse("enter => a\u{1b}[2J b");
        assert_eq!(d.apply("press enter"), "press a [2J b");
    }
}
