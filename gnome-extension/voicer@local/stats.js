// Words dictated and seconds spent dictating them, per day, from the voicer service
// (`Stats`: [['2026-11-14', 1240, 610], ...]). Shared by the menu (today) and the preferences
// window (last 7 days, totals). Only counts exist: no text is kept.
import GLib from 'gi://GLib';

// Typing speed the time estimate assumes, in words per minute: a typical speed while composing
// (thinking included), which is what the dictation seconds include too.
export const TYPING_WPM = 40;

// Local date of `daysAgo` days back, as the service writes it ('2026-11-14').
export function dayKey(daysAgo = 0) {
    return GLib.DateTime.new_now_local().add_days(-daysAgo).format('%F');
}

// [[day, words, secs], ...] as returned by the service → Map day → {words, secs}.
export function byDay(days) {
    return new Map(days.map(([d, w, s]) => [d, {words: Number(w), secs: Number(s)}]));
}

// Totals of several days ({words, secs}; missing days count as nothing).
export function total(list) {
    return list.reduce((a, d) => ({words: a.words + (d?.words ?? 0), secs: a.secs + (d?.secs ?? 0)}),
        {words: 0, secs: 0});
}

// Minutes saved: typing the words would have taken this much longer than dictating them.
export function savedMinutes({words = 0, secs = 0} = {}) {
    return Math.max(0, Math.round(words / TYPING_WPM - secs / 60));
}

// 'about 21 min', 'about 2 h 5 min', 'under 1 min'.
export function savedTime(day) {
    const min = savedMinutes(day);
    if (min < 1)
        return 'under 1 min';
    if (min < 60)
        return `about ${min} min`;
    const h = Math.floor(min / 60);
    return min % 60 ? `about ${h} h ${min % 60} min` : `about ${h} h`;
}

// '1,240 words · about 21 min saved'.
export function describe(day = {}) {
    const n = day.words ?? 0;
    const unit = n === 1 ? 'word' : 'words';
    return `${n.toLocaleString()} ${unit} · ${savedTime(day)} saved`;
}
