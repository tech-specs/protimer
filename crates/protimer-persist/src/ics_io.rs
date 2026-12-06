//! Minimal, defensive iCalendar (RFC 5545) rundown import.
//!
//! Only what a rundown needs is read from each `VEVENT`: `SUMMARY` (title),
//! `DTSTART` (time of day), `DTEND` or `DURATION` (planned length),
//! `DESCRIPTION` (notes) and `LOCATION` (kept as presenter only when no
//! organizer-style data exists, so it is ignored here). Everything else,
//! including alarms, attachments and recurrence rules, is skipped.
//!
//! Hostile-input limits: the file size cap from [`crate::guard`], a
//! component nesting depth limit, a cap on unfolded line length, and the
//! segment cap. Nothing is ever fetched (`ATTACH`/`URL` are ignored) and the
//! parser is iterative, so nesting cannot overflow the stack.

use crate::guard::{clamp_field, read_bounded, MAX_SEGMENTS};
use crate::PersistError;
use protimer_core::{Rundown, Segment, TimeOfDay};
use std::path::Path;
use std::time::Duration;

/// Deepest `BEGIN:` nesting accepted (VCALENDAR > VEVENT > VALARM is 3).
pub const MAX_DEPTH: usize = 8;
/// Longest unfolded content line accepted.
pub const MAX_LINE_CHARS: usize = 16 * 1024;
const DEFAULT_PLANNED: Duration = Duration::from_secs(600);

pub fn import_ics(path: &Path) -> Result<Rundown, PersistError> {
    let raw = read_bounded(path)?;
    let text = String::from_utf8_lossy(&raw);
    parse_ics(&text)
}

#[derive(Default)]
struct Ev {
    title: String,
    notes: String,
    start: Option<(TimeOfDay, i64)>,
    end: Option<i64>,
    duration: Option<Duration>,
}

fn invalid(msg: impl Into<String>) -> PersistError {
    PersistError::Invalid(msg.into())
}

/// Unfold RFC 5545 continuation lines (a leading space or tab continues the
/// previous line), enforcing the line length cap.
fn unfold(text: &str) -> Result<Vec<String>, PersistError> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(cont) = line.strip_prefix([' ', '\t']) {
            match out.last_mut() {
                Some(last) => last.push_str(cont),
                None => continue,
            }
        } else {
            out.push(line.to_string());
        }
        if out.last().is_some_and(|l| l.len() > MAX_LINE_CHARS) {
            return Err(invalid("calendar line too long"));
        }
    }
    Ok(out)
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `DTSTART` value to (time of day, seconds-of-epoch-ish ordinal). Accepts
/// `YYYYMMDDTHHMMSS[Z]`. All-day dates (no `T`) carry no time and are None.
fn parse_dt(v: &str) -> Option<(TimeOfDay, i64)> {
    let v = v.trim().trim_end_matches('Z');
    let (date, time) = v.split_once('T')?;
    if date.len() != 8 || time.len() < 4 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = |s: &str| s.parse::<i64>().ok();
    let h = digits(time.get(0..2)?)?;
    let m = digits(time.get(2..4)?)?;
    let s = time.get(4..6).and_then(digits).unwrap_or(0);
    if h > 23 || m > 59 || s > 60 {
        return None;
    }
    let year = digits(&date[0..4])?;
    let month = digits(&date[4..6])?;
    let dom = digits(&date[6..8])?;
    if !(1..=12).contains(&month) || dom < 1 || dom > days_in_month(year, month) {
        return None;
    }
    let day = days_from_civil(year, month, dom);
    let tod = TimeOfDay::from_minutes((h * 60 + m) as u32);
    Some((tod, day * 86_400 + h * 3600 + m * 60 + s))
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`), so consecutive calendar days always differ by one,
/// including across month and year boundaries.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// RFC 5545 `DURATION` (`PT1H30M`, `P1DT2H`, `PT45S`). Weeks and negative
/// durations are refused.
fn parse_ics_duration(v: &str) -> Option<Duration> {
    let v = v.trim().strip_prefix('+').unwrap_or(v.trim());
    let rest = v.strip_prefix('P')?;
    let mut total: u64 = 0;
    let mut num = String::new();
    let mut in_time = false;
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => {
                if num.len() > 9 {
                    return None;
                }
                num.push(c);
            }
            _ => {
                let n: u64 = num.parse().ok()?;
                num.clear();
                total = total.checked_add(match (c, in_time) {
                    ('D', false) => n.checked_mul(86_400)?,
                    ('H', true) => n.checked_mul(3600)?,
                    ('M', true) => n.checked_mul(60)?,
                    ('S', true) => n,
                    _ => return None,
                })?;
            }
        }
    }
    num.is_empty().then(|| Duration::from_secs(total))
}

/// Parse iCalendar text into a rundown, ordered by start time.
pub fn parse_ics(text: &str) -> Result<Rundown, PersistError> {
    // Outlook and other Windows exporters write a UTF-8 BOM, as for CSV.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines = unfold(text)?;
    let mut stack: Vec<String> = Vec::new();
    let mut events: Vec<Ev> = Vec::new();
    let mut cur: Option<Ev> = None;
    let mut saw_calendar = false;

    for line in &lines {
        if line.trim().is_empty() {
            continue;
        }
        let Some((name_params, value)) = line.split_once(':') else {
            continue;
        };
        let name = name_params
            .split(';')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        let value_up = value.trim().to_ascii_uppercase();
        match name.as_str() {
            "BEGIN" => {
                if stack.len() >= MAX_DEPTH {
                    return Err(invalid("calendar nesting too deep"));
                }
                if stack.is_empty() {
                    if value_up != "VCALENDAR" {
                        return Err(invalid("not an iCalendar file"));
                    }
                    saw_calendar = true;
                }
                if value_up == "VEVENT" && stack.len() == 1 {
                    cur = Some(Ev::default());
                }
                stack.push(value_up);
                continue;
            }
            "END" => {
                if stack.pop().as_deref() != Some(value_up.as_str()) {
                    return Err(invalid("mismatched BEGIN/END in calendar"));
                }
                if value_up == "VEVENT" && stack.len() == 1 {
                    if let Some(ev) = cur.take() {
                        events.push(ev);
                        if events.len() > MAX_SEGMENTS {
                            return Err(invalid(format!(
                                "calendar has more than {MAX_SEGMENTS} events"
                            )));
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        // Properties only count directly inside a top-level VEVENT, so a
        // nested VALARM's DESCRIPTION cannot overwrite the event's notes.
        if stack.len() != 2 || stack[1] != "VEVENT" {
            continue;
        }
        let Some(ev) = cur.as_mut() else { continue };
        match name.as_str() {
            "SUMMARY" => ev.title = clamp_field(&unescape(value)),
            "DESCRIPTION" => ev.notes = clamp_field(&unescape(value)),
            "DTSTART" => ev.start = parse_dt(value),
            "DTEND" => ev.end = parse_dt(value).map(|(_, t)| t),
            "DURATION" => ev.duration = parse_ics_duration(value),
            _ => {}
        }
    }
    if !saw_calendar {
        return Err(invalid("not an iCalendar file"));
    }
    if !stack.is_empty() {
        return Err(invalid("calendar is truncated (unclosed BEGIN)"));
    }

    events.sort_by_key(|e| e.start.map(|(_, t)| t).unwrap_or(i64::MAX));
    let segments = events
        .into_iter()
        .filter(|e| !e.title.is_empty())
        .map(|e| {
            let planned = e
                .duration
                .or_else(|| match (e.start, e.end) {
                    (Some((_, s)), Some(end)) if end > s => {
                        Some(Duration::from_secs((end - s) as u64))
                    }
                    _ => None,
                })
                .unwrap_or(DEFAULT_PLANNED);
            let mut seg = Segment::new(e.title, planned);
            seg.notes = e.notes;
            seg.scheduled_start = e.start.map(|(t, _)| t);
            seg
        })
        .collect();
    Ok(Rundown { segments })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
BEGIN:VEVENT\r\nSUMMARY:Keynote\r\nDTSTART:20261029T093000\r\nDTEND:20261029T101500\r\n\
DESCRIPTION:Main stage\\, mic 1\r\nBEGIN:VALARM\r\nDESCRIPTION:alarm text\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nSUMMARY:Doors\r\nDTSTART:20261029T090000Z\r\nDURATION:PT30M\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nSUMMARY:Long \r\n title\r\nDTSTART:20261029T110000\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

    #[test]
    fn imports_events_in_start_order() {
        let r = parse_ics(GOOD).unwrap();
        let titles: Vec<_> = r.segments.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Doors", "Keynote", "Long title"]);
        assert_eq!(r.segments[0].planned, Duration::from_secs(1800));
        assert_eq!(r.segments[1].planned, Duration::from_secs(45 * 60));
        assert_eq!(r.segments[1].notes, "Main stage, mic 1");
        assert_eq!(
            r.segments[1].scheduled_start.unwrap().minutes(),
            9 * 60 + 30
        );
        assert_eq!(r.segments[2].planned, DEFAULT_PLANNED);
    }

    #[test]
    fn deep_nesting_is_refused() {
        let mut s = String::from("BEGIN:VCALENDAR\n");
        for _ in 0..100_000 {
            s.push_str("BEGIN:X\n");
        }
        assert!(parse_ics(&s).is_err());
    }

    #[test]
    fn malformed_files_are_refused() {
        for bad in [
            "",
            "hello world",
            "BEGIN:VEVENT\nEND:VEVENT\n",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:x\n",
        ] {
            assert!(parse_ics(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn huge_line_is_refused() {
        let s = format!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:{}\nEND:VEVENT\nEND:VCALENDAR\n",
            "a".repeat(MAX_LINE_CHARS + 1)
        );
        assert!(parse_ics(&s).is_err());
    }

    #[test]
    fn too_many_events_is_refused() {
        let mut s = String::from("BEGIN:VCALENDAR\n");
        for _ in 0..=MAX_SEGMENTS {
            s.push_str("BEGIN:VEVENT\nSUMMARY:x\nEND:VEVENT\n");
        }
        s.push_str("END:VCALENDAR\n");
        assert!(parse_ics(&s).is_err());
    }

    #[test]
    fn hostile_values_do_not_panic() {
        let s = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:x\nDTSTART:2026é029T9\n\
DURATION:P99999999999999999999D\nDTEND:garbage\nATTACH:http://example.invalid/x\n\
END:VEVENT\nEND:VCALENDAR\n";
        let r = parse_ics(s).unwrap();
        assert_eq!(r.segments[0].scheduled_start, None);
        assert_eq!(r.segments[0].planned, DEFAULT_PLANNED);
    }

    #[test]
    fn durations() {
        assert_eq!(
            parse_ics_duration("PT1H30M"),
            Some(Duration::from_secs(5400))
        );
        assert_eq!(
            parse_ics_duration("P1DT1S"),
            Some(Duration::from_secs(86_401))
        );
        assert_eq!(parse_ics_duration("-PT5M"), None);
        assert_eq!(parse_ics_duration("P2W"), None);
        assert_eq!(parse_ics_duration("PT5"), None);
    }

    // Bugbot (PR #42): DTEND across a month or year boundary.
    fn one_event(start: &str, end: &str) -> String {
        format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Late show\r\nDTSTART:{start}\r\nDTEND:{end}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    }

    #[test]
    fn bugbot_duration_across_month_and_year_boundaries() {
        for (start, end, secs) in [
            ("20261031T230000", "20261101T010000", 7200),
            ("20261231T230000", "20270101T003000", 5400),
            ("20280228T233000", "20280229T000000", 1800),
            ("20270228T233000", "20270301T000000", 1800),
        ] {
            let r = parse_ics(&one_event(start, end)).unwrap();
            assert_eq!(
                r.segments[0].planned,
                Duration::from_secs(secs),
                "{start}..{end}"
            );
        }
    }

    #[test]
    fn bugbot_rejects_impossible_dates() {
        assert!(parse_dt("20261301T100000").is_none());
        assert!(parse_dt("20270229T100000").is_none());
        assert!(parse_dt("20261100T100000").is_none());
    }

    // Bugbot (PR #42): a UTF-8 BOM before BEGIN:VCALENDAR.
    #[test]
    fn bugbot_import_accepts_utf8_bom() {
        let text = format!(
            "\u{feff}{}",
            one_event("20261028T100000", "20261028T103000")
        );
        let r = parse_ics(&text).unwrap();
        assert_eq!(r.segments.len(), 1);
        let dir = std::env::temp_dir().join(format!("protimer-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bom.ics");
        std::fs::write(&path, text.as_bytes()).unwrap();
        let imported = import_ics(&path);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(imported.unwrap().segments.len(), 1);
    }
}
