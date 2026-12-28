//! CSV rundown interchange. Producers live in Excel/Sheets; this is the
//! bridge.
//!
//! Two shapes are accepted:
//! - **With a header row** — columns are matched by NAME, in any order, so a
//!   real producer rundown that leads with the time of day imports as-is.
//!   A row counts as a header when it names a title column plus at least one
//!   other known column.
//!   Recognised: title/segment/name/item, presenter/speaker, duration/
//!   length/planned, notes, start/time/scheduled, anchor/fixed/hard.
//! - **Without a header** — the original positional order is assumed:
//!   title, presenter, duration, notes.
//!
//! Start times never go through duration parsing: `09:00` as a duration
//! means nine minutes (MM:SS), so mixing the two would silently corrupt a
//! rundown.

use crate::PersistError;
use protimer_core::{Rundown, Segment, TimeOfDay};
use std::path::Path;
use std::time::Duration;

/// Parse a human duration field. Bare numbers are MINUTES (rundowns think in
/// minutes). Accepted: `12`, `12:30` (MM:SS), `1:12:30` (H:MM:SS), `90s`,
/// `12m`, `1h`, `1h30m`, `1h30m15s`.
pub fn parse_duration_field(raw: &str) -> Option<Duration> {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        let nums: Option<Vec<u64>> = parts
            .iter()
            .map(|p| p.trim().parse::<f64>().ok().map(|v| v as u64))
            .collect();
        let nums = nums?;
        return match nums.as_slice() {
            [m, sec] => Some(Duration::from_secs(m * 60 + sec)),
            [h, m, sec] => Some(Duration::from_secs(h * 3600 + m * 60 + sec)),
            _ => None,
        };
    }
    if s.chars().any(|c| c.is_alphabetic()) {
        // Unit suffix form: 1h30m15s / 90s / 12m
        let mut total: u64 = 0;
        let mut num = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
            } else if !c.is_whitespace() {
                let v: f64 = num.parse().ok()?;
                num.clear();
                total += match c {
                    'h' => (v * 3600.0) as u64,
                    'm' => (v * 60.0) as u64,
                    's' => v as u64,
                    _ => return None,
                };
            }
        }
        if !num.is_empty() {
            return None; // trailing number without a unit
        }
        return Some(Duration::from_secs(total));
    }
    // Bare number: minutes.
    let mins: f64 = s.parse().ok()?;
    Some(Duration::from_secs((mins * 60.0) as u64))
}

pub fn format_duration(d: Duration) -> String {
    let total = d.as_secs();
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Which column holds what, resolved from a header row.
#[derive(Debug, Default, Clone, Copy)]
struct Columns {
    title: Option<usize>,
    presenter: Option<usize>,
    duration: Option<usize>,
    notes: Option<usize>,
    start: Option<usize>,
    anchor: Option<usize>,
}

impl Columns {
    /// Positional fallback: the layout this importer accepted before header
    /// mapping existed, so headerless files keep working byte-for-byte.
    fn positional() -> Self {
        Self {
            title: Some(0),
            presenter: Some(1),
            duration: Some(2),
            notes: Some(3),
            start: None,
            anchor: None,
        }
    }

    /// Read a header row, or `None` if this row doesn't look like one.
    ///
    /// A header must name a title column and at least one other known
    /// column. That two-of-a-kind rule is what keeps a data row whose first
    /// cell happens to read "Notes" from eating the first segment, while
    /// still recognising a producer sheet that leads with the time.
    fn from_header(fields: &[String]) -> Option<Self> {
        let mut c = Self::default();
        let mut matched = 0usize;
        for (i, raw) in fields.iter().enumerate() {
            let name = raw.trim().to_lowercase();
            let slot = match name.as_str() {
                "title" | "segment" | "name" | "item" => &mut c.title,
                "presenter" | "speaker" => &mut c.presenter,
                "duration" | "length" | "planned" => &mut c.duration,
                "notes" | "note" => &mut c.notes,
                "start" | "time" | "scheduled" | "start time" => &mut c.start,
                "anchor" | "fixed" | "hard" => &mut c.anchor,
                _ => continue,
            };
            // First occurrence wins; duplicate headers don't reshuffle.
            if slot.is_none() {
                *slot = Some(i);
                matched += 1;
            }
        }
        (c.title.is_some() && matched >= 2).then_some(c)
    }
}

/// Truthy spellings a producer might put in an anchor column.
fn parse_bool_field(raw: &str) -> bool {
    matches!(
        raw.trim().to_lowercase().as_str(),
        "1" | "y" | "yes" | "true" | "x" | "anchor" | "fixed" | "hard"
    )
}

pub fn import_csv(path: &Path) -> Result<Rundown, PersistError> {
    let raw = std::fs::read(path)?;
    // Strip a UTF-8 BOM (Excel loves to add one).
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw).to_vec();
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(raw.as_slice());

    let mut segments = Vec::new();
    let mut first = true;
    let mut cols = Columns::positional();
    for record in reader.records() {
        let record = record?;
        let fields: Vec<String> = record.iter().map(|f| f.to_string()).collect();
        if first {
            first = false;
            if let Some(mapped) = Columns::from_header(&fields) {
                cols = mapped;
                continue;
            }
        }
        let cell = |idx: Option<usize>| -> &str {
            idx.and_then(|i| fields.get(i))
                .map(|s| s.trim())
                .unwrap_or("")
        };
        let title = cell(cols.title);
        if title.is_empty() {
            continue;
        }
        let duration =
            parse_duration_field(cell(cols.duration)).unwrap_or(Duration::from_secs(600));
        let mut seg = Segment::new(title, duration);
        seg.presenter = cell(cols.presenter).to_string();
        seg.notes = cell(cols.notes).to_string();
        // Times use TimeOfDay only — never the duration parser (see the
        // module note: "09:00" as a duration is nine minutes).
        seg.scheduled_start = TimeOfDay::parse(cell(cols.start));
        seg.anchor = seg.scheduled_start.is_some() && parse_bool_field(cell(cols.anchor));
        segments.push(seg);
    }
    Ok(Rundown { segments })
}

pub fn export_csv(path: &Path, rundown: &Rundown) -> Result<(), PersistError> {
    let mut writer = csv::Writer::from_path(path)?;
    // start/anchor are appended AFTER the original four, so a consumer
    // reading only the historical columns is unaffected.
    writer.write_record(["title", "presenter", "duration", "notes", "start", "anchor"])?;
    for seg in &rundown.segments {
        writer.write_record([
            seg.title.as_str(),
            seg.presenter.as_str(),
            &format_duration(seg.planned),
            seg.notes.as_str(),
            // Unwrapped, so a past-midnight start reads back as itself.
            &seg.scheduled_start
                .map(|t| t.format_show_day())
                .unwrap_or_default(),
            if seg.anchor { "yes" } else { "" },
        ])?;
    }
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_forms() {
        let cases = [
            ("12", 12 * 60),
            ("12:30", 12 * 60 + 30),
            ("1:12:30", 3600 + 12 * 60 + 30),
            ("90s", 90),
            ("12m", 12 * 60),
            ("1h", 3600),
            ("1h30m", 3600 + 1800),
            ("1h30m15s", 3600 + 1800 + 15),
            (" 5 ", 300),
            ("2.5", 150),
        ];
        for (raw, want) in cases {
            assert_eq!(
                parse_duration_field(raw),
                Some(Duration::from_secs(want)),
                "parsing {raw:?}"
            );
        }
        assert_eq!(parse_duration_field(""), None);
        assert_eq!(parse_duration_field("abc"), None);
    }

    #[test]
    fn import_messy_real_world_csv() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rundown.csv");
        // Excel-style: BOM, CRLF, quoted commas, header row, extra column.
        let data = "\u{feff}Title,Presenter,Duration,Notes,Room\r\n\
            \"Welcome, Opening\",Alex Chen,5:00,Check mic,Main\r\n\
            Keynote,\"Dr. Maria Lopez\",45,,Main\r\n\
            \r\n\
            Panel,,30:00,\"Three guests, one mod\",Main\r\n";
        std::fs::write(&path, data).unwrap();

        let rundown = import_csv(&path).unwrap();
        assert_eq!(rundown.segments.len(), 3);
        assert_eq!(rundown.segments[0].title, "Welcome, Opening");
        assert_eq!(rundown.segments[0].presenter, "Alex Chen");
        assert_eq!(rundown.segments[0].planned, Duration::from_secs(300));
        // Bare 45 = 45 minutes.
        assert_eq!(rundown.segments[1].planned, Duration::from_secs(45 * 60));
        assert_eq!(rundown.segments[2].notes, "Three guests, one mod");
    }

    #[test]
    fn header_columns_map_by_name_in_any_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("producer.csv");
        // A real producer rundown: time first, header names that aren't ours,
        // and a start column whose values would parse as durations too.
        let data = "Start,Segment,Speaker,Length,Anchor,Note\n\
            09:00,Doors,,30,,house open\n\
            09:30,Welcome,Alex,10,,\n\
            12:00,Lunch,,60,yes,hard stop\n";
        std::fs::write(&path, data).unwrap();

        let r = import_csv(&path).unwrap();
        assert_eq!(r.segments.len(), 3);
        // "09:00" in the start column is 9am, NOT the nine minutes the
        // duration parser would read it as.
        assert_eq!(r.segments[0].scheduled_start, TimeOfDay::parse("09:00"));
        assert_eq!(r.segments[0].planned, Duration::from_secs(30 * 60));
        assert_eq!(r.segments[0].notes, "house open");
        assert_eq!(r.segments[1].presenter, "Alex");
        assert!(!r.segments[1].anchor);
        assert_eq!(r.segments[2].scheduled_start.unwrap().minutes(), 12 * 60);
        assert!(r.segments[2].anchor);
    }

    #[test]
    fn an_anchor_without_a_start_time_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loose.csv");
        std::fs::write(&path, "Title,Duration,Anchor\nFloater,15,yes\n").unwrap();
        let r = import_csv(&path).unwrap();
        // Anchoring means "start at this clock time"; with no time it is
        // meaningless, so it must not survive import.
        assert_eq!(r.segments[0].scheduled_start, None);
        assert!(!r.segments[0].anchor);
    }

    #[test]
    fn headerless_files_keep_the_original_positional_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.csv");
        std::fs::write(&path, "Welcome,Alex,5:00,mic check\n").unwrap();
        let r = import_csv(&path).unwrap();
        assert_eq!(r.segments[0].title, "Welcome");
        assert_eq!(r.segments[0].presenter, "Alex");
        assert_eq!(r.segments[0].planned, Duration::from_secs(300));
        assert_eq!(r.segments[0].notes, "mic check");
        assert_eq!(r.segments[0].scheduled_start, None);
    }

    #[test]
    fn export_import_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.csv");
        let mut rundown = Rundown::default();
        let mut seg = Segment::new("Opening", Duration::from_secs(3725));
        seg.presenter = "MC".into();
        seg.notes = "note, with comma".into();
        rundown.segments.push(seg);
        rundown
            .segments
            .push(Segment::new("Close", Duration::from_secs(90)));

        export_csv(&path, &rundown).unwrap();
        let back = import_csv(&path).unwrap();
        assert_eq!(back.segments.len(), 2);
        assert_eq!(back.segments[0].planned, Duration::from_secs(3725));
        assert_eq!(back.segments[0].notes, "note, with comma");
        assert_eq!(back.segments[1].planned, Duration::from_secs(90));
    }

    #[test]
    fn schedule_survives_export_and_reimport() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sched.csv");
        let mut rundown = Rundown::default();
        rundown.segments.push(
            Segment::new("Welcome", Duration::from_secs(600))
                .at(TimeOfDay::parse("09:00").unwrap()),
        );
        rundown.segments.push(
            Segment::new("Lunch", Duration::from_secs(3600))
                .at(TimeOfDay::parse("12:00").unwrap())
                .anchored(),
        );
        rundown
            .segments
            .push(Segment::new("Open floor", Duration::from_secs(900)));

        export_csv(&path, &rundown).unwrap();
        let back = import_csv(&path).unwrap();
        assert_eq!(back.segments.len(), 3);
        assert_eq!(back.segments[0].scheduled_start.unwrap().minutes(), 9 * 60);
        assert!(!back.segments[0].anchor);
        assert_eq!(back.segments[1].scheduled_start.unwrap().minutes(), 12 * 60);
        assert!(back.segments[1].anchor);
        assert_eq!(back.segments[1].planned, Duration::from_secs(3600));
        // Untimed segments stay untimed.
        assert_eq!(back.segments[2].scheduled_start, None);
    }

    #[test]
    fn past_midnight_starts_survive_export_and_reimport() {
        // 26:30 is 02:30 on the show's own next morning. Exporting the
        // wrapped display form would re-import it a day early.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("late.csv");
        let late = TimeOfDay::parse("26:30").unwrap();
        let mut rundown = Rundown::default();
        rundown
            .segments
            .push(Segment::new("Last set", Duration::from_secs(1800)).at(late));
        export_csv(&path, &rundown).unwrap();
        let back = import_csv(&path).unwrap();
        assert_eq!(back.segments[0].scheduled_start, Some(late));
    }
}
