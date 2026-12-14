//! The three latest dictations, in memory only. Streaming chunks update one entry; stable IDs
//! prevent an open correction dialog from changing a newer dictation by accident. Each entry
//! also keeps the text as spoken, before filler/restart removal and spoken corrections, so a cleanup that
//! went wrong can be undone by hand.
use std::collections::VecDeque;

const LIMIT: usize = 3;

struct Entry {
    id: u32,
    text: String,
    spoken: String,
}

#[derive(Default)]
pub struct Recent {
    next_id: u32,
    entries: VecDeque<Entry>,
}

fn join(to: &mut String, text: &str) {
    if !to.is_empty() && !text.is_empty() {
        to.push(' ');
    }
    to.push_str(text);
}

impl Recent {
    /// `spoken` is the same chunk before cleanup; it equals `text` when nothing was removed.
    pub fn append(&mut self, session: Option<u32>, text: &str, spoken: &str) -> u32 {
        if let Some(e) = session.and_then(|id| self.entries.iter_mut().find(|e| e.id == id)) {
            join(&mut e.text, text);
            join(&mut e.spoken, spoken);
            return e.id;
        }
        self.next_id = self.next_id.wrapping_add(1);
        let entry = Entry { id: self.next_id, text: text.to_string(), spoken: spoken.to_string() };
        self.entries.push_front(entry);
        self.entries.truncate(LIMIT);
        self.next_id
    }

    pub fn last(&self) -> Option<&str> {
        self.entries.front().map(|e| e.text.as_str())
    }

    pub fn list(&self) -> Vec<(u32, String)> {
        self.entries.iter().map(|e| (e.id, e.text.clone())).collect()
    }

    /// The same sessions as `list`, as spoken. A correction made in the dialog changes only `text`.
    pub fn spoken(&self) -> Vec<(u32, String)> {
        self.entries.iter().map(|e| (e.id, e.spoken.clone())).collect()
    }

    /// Check the snapshot as well as the ID: a chunk may have arrived while the dialog was open.
    pub fn correct(&mut self, id: u32, original: &str, fixed: &str) -> Result<(), String> {
        let entry = self.entries.iter_mut().find(|e| e.id == id)
            .ok_or("That dictation is no longer available. Open Fix last dictation again.")?;
        if entry.text != original {
            return Err("That dictation changed. Open Fix last dictation again to include the latest text.".into());
        }
        if fixed.is_empty() {
            return Err("The corrected dictation is empty.".into());
        }
        entry.text = fixed.to_string();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_three_sessions_not_three_chunks() {
        let mut recent = Recent::default();
        recent.append(None, "first", "first");
        let second = recent.append(None, "second", "second");
        recent.append(Some(second), "continued", "continued");
        recent.append(None, "third", "third");
        assert_eq!(recent.list().iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["third", "second continued", "first"]);
        recent.append(None, "fourth", "fourth");
        assert_eq!(recent.list().iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["fourth", "third", "second continued"]);
    }

    #[test]
    fn correction_targets_its_snapshot_and_survives_later_chunks() {
        let mut recent = Recent::default();
        let id = recent.append(None, "Hello Cloud.", "Hello Cloud.");
        recent.correct(id, "Hello Cloud.", "Hello Claude.").unwrap();
        recent.append(Some(id), "Continue.", "Continue.");
        assert_eq!(recent.last(), Some("Hello Claude. Continue."));
        assert!(recent.correct(id, "Hello Cloud.", "stale correction").is_err());
        assert!(recent.correct(id, "Hello Claude. Continue.", "").is_err());
        let newer = recent.append(None, "newer session", "newer session");
        recent.correct(id, "Hello Claude. Continue.", "older session corrected").unwrap();
        assert_eq!(recent.list()[0], (newer, "newer session".into()));
        recent.append(None, "another", "another");
        recent.append(None, "latest", "latest");
        assert!(recent.correct(id, "older session corrected", "evicted").is_err());
    }

    #[test]
    fn spoken_text_follows_the_session_and_ignores_dialog_corrections() {
        let mut recent = Recent::default();
        let id = recent.append(None, "We meet on Tuesday.", "We meet on Monday, sorry, on Tuesday.");
        recent.append(Some(id), "Bye.", "Um, bye.");
        recent.correct(id, "We meet on Tuesday. Bye.", "We meet on Wednesday. Bye.").unwrap();
        assert_eq!(recent.last(), Some("We meet on Wednesday. Bye."));
        assert_eq!(recent.spoken(), [(id, "We meet on Monday, sorry, on Tuesday. Um, bye.".into())]);
    }
}
