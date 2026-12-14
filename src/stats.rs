//! Usage statistics: words dictated and seconds spent dictating them, per day; nothing else (no
//! text, no times of day, no apps). Kept in `~/.local/state/voicer/stats.tsv`, one line per day
//! with dictation, oldest first: `2026-11-14<TAB>1240<TAB>610`. About 6 KB per year, so the whole
//! history stays. Shown in the extension's menu (today) and preferences (last 7 days, totals),
//! where the time saved is the typing time of the words minus the seconds.
//!
//! Statistics must never get in the way of dictation: a file that can't be read or written is
//! reported on stderr and otherwise ignored.
use std::path::PathBuf;
use std::sync::Mutex;

/// One writer at a time (the worker adds, D-Bus clears).
static LOCK: Mutex<()> = Mutex::new(());

/// Speaking speed assumed for lines written before seconds were counted (words only), in words
/// per minute: their dictation time is estimated from it, so older days don't jump.
const SPEAKING_WPM: u32 = 140;

/// One day: date, words dictated, seconds spent dictating them.
pub type Day = (String, u32, u32);

fn path() -> Option<PathBuf> {
    dirs::state_dir().map(|d| d.join("voicer/stats.tsv"))
}

/// Today's local date as `YYYY-MM-DD`.
fn today() -> String {
    // SAFETY: localtime_r only writes the `tm` we pass; a zeroed tm is a valid starting value.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
    }
}

/// Words in a dictated chunk, as a reader would count them.
pub fn words(text: &str) -> u32 {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count() as u32
}

fn parse(text: &str) -> Vec<Day> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let day = f.next()?.to_string();
            let words: u32 = f.next()?.trim().parse().ok()?;
            let secs = match f.next() {
                Some(s) => s.trim().parse().ok()?,
                None => words.saturating_mul(60) / SPEAKING_WPM,
            };
            Some((day, words, secs))
        })
        .collect()
}

/// Add `words` and `secs` to `day` (appended, or added to its line; days stay in order).
fn add_to(days: &mut Vec<Day>, day: &str, words: u32, secs: u32) {
    match days.iter_mut().find(|(d, ..)| d == day) {
        Some((_, w, s)) => {
            *w = w.saturating_add(words);
            *s = s.saturating_add(secs);
        }
        None => {
            days.push((day.to_string(), words, secs));
            days.sort();
        }
    }
}

/// Words and seconds per day, oldest first (days without dictation are left out).
pub fn days() -> Vec<Day> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

/// Count the words of a pasted chunk for today, with the time it took: `secs` is the chunk's
/// audio, plus the wait for the text when the recording was stopped.
pub fn record(text: &str, secs: f32) {
    let n = words(text);
    if n == 0 {
        return;
    }
    let _guard = LOCK.lock().unwrap();
    let mut days = days();
    add_to(&mut days, &today(), n, secs.max(0.0).round() as u32);
    if let Err(e) = write(&days) {
        eprintln!("stats: {e}");
    }
}

/// Forget all statistics.
pub fn clear() -> Result<(), String> {
    let _guard = LOCK.lock().unwrap();
    match path().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn write(days: &[Day]) -> std::io::Result<()> {
    let Some(p) = path() else { return Ok(()) };
    let text: String = days.iter().map(|(d, w, s)| format!("{d}\t{w}\t{s}\n")).collect();
    crate::private_files::write(&p, &text)
}

#[test]
fn counts_words_not_punctuation() {
    assert_eq!(words("Hallo Welt, wie geht's? – gut."), 5);
    assert_eq!(words("  "), 0);
}

#[test]
fn adds_per_day_in_order() {
    let mut days = parse("2026-11-12\t10\t5\n2026-11-14\t5\t3\nbroken line\n");
    add_to(&mut days, "2026-11-14", 3, 2);
    add_to(&mut days, "2026-11-13", 7, 4);
    assert_eq!(
        days,
        [("2026-11-12".into(), 10, 5), ("2026-11-13".into(), 7, 4), ("2026-11-14".into(), 8, 5)]
    );
}

#[test]
fn estimates_seconds_for_old_lines() {
    // Written before seconds were counted: 280 words at 140 per minute are 2 minutes.
    let mut days = parse("2026-11-12\t280\n2026-11-13\t70\tx\n");
    assert_eq!(days, [("2026-11-12".into(), 280, 120)]);
    // Today's line can be half old, half new: the estimate is kept, new seconds are added.
    add_to(&mut days, "2026-11-12", 10, 6);
    assert_eq!(days, [("2026-11-12".into(), 290, 126)]);
}

#[test]
fn today_is_a_date() {
    let t = today();
    assert_eq!((t.len(), &t[4..5], &t[7..8]), (10, "-", "-"));
}
