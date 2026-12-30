//! Rundown interchange with spreadsheets: CSV files, and rows pasted straight
//! from Excel or Google Sheets. Importing never applies anything itself: the
//! operator previews the rows, with a note on every cell that was not
//! understood, and then decides.
//!
//! Two shapes are accepted:
//! - **With a header row** — columns are matched by NAME, in any order, so a
//!   real producer rundown that leads with the time of day imports as-is.
//!   A row counts as a header when it names a title column plus at least one
//!   other known column.
//!   Recognised: title/segment/name/item, presenter/speaker, duration/
//!   length/planned, notes, start/time/scheduled, anchor/fixed/hard.
//! - **Without a header** — the positional order is title, presenter,
//!   duration, notes; or title, duration, notes when the second column of the
//!   first row is a duration and the third is not.
//!
//! Start times never go through duration parsing: `09:00` as a duration
//! means nine minutes (MM:SS), so mixing the two would silently corrupt a
//! rundown.
//!
//! Telling tabs, semicolons and commas apart outside quotes, and the
//! title-duration-notes order, are adapted from `parseRundownCSV` in ProTimer
//! by Srdjan Kotarlic (MIT, see THIRD_PARTY_NOTICES.md):
//! <https://github.com/srdjankotarlic/protimer/blob/ce2daafa75589d20635a2c89bf0866a2952cdc52/controller.html#L2694-L2724>

use crate::PersistError;
use hardout_core::{Rundown, Segment, TimeOfDay};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

/// What a row gets when its duration cannot be read (always noted on the row).
const FALLBACK_DURATION: Duration = Duration::from_secs(600);

/// Longest believable segment. Anything above is a misread cell, not a plan.
const MAX_DURATION_SECS: f64 = 48.0 * 3600.0;

/// Parse a human duration field. Bare numbers are MINUTES (rundowns think in
/// minutes). Accepted: `12`, `12:30` (MM:SS), `1:12:30` (H:MM:SS), `90s`,
/// `12m`, `45 min`, `1h`, `1h30m`, `1 hr 30 mins`.
pub fn parse_duration_field(raw: &str) -> Option<Duration> {
    let s = raw.trim().to_lowercase();
    let secs = if s.contains(':') {
        let parts: Vec<f64> = s
            .split(':')
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        if parts.iter().any(|v| *v < 0.0) {
            return None;
        }
        match parts.as_slice() {
            [m, sec] => m * 60.0 + sec,
            [h, m, sec] => h * 3600.0 + m * 60.0 + sec,
            _ => return None,
        }
    } else if s.chars().any(char::is_alphabetic) {
        parse_unit_form(&s)?
    } else {
        s.parse::<f64>().ok()? * 60.0
    };
    (0.0..=MAX_DURATION_SECS)
        .contains(&secs)
        .then(|| Duration::from_secs(secs as u64))
}

/// `1h30m15s`, `90s`, `45 min`, in seconds.
fn parse_unit_form(s: &str) -> Option<f64> {
    let mut rest = s;
    let mut total = 0.0;
    while !rest.is_empty() {
        let unit_at = rest.find(|c: char| c.is_alphabetic())?;
        let (num, tail) = rest.split_at(unit_at);
        let unit_len = tail
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(unit_len);
        let scale = match unit {
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            _ => return None,
        };
        total += num.trim().parse::<f64>().ok()? * scale;
        rest = tail.trim_start_matches(['.', ' ']);
    }
    Some(total)
}

/// Parse a start-time cell: everything [`TimeOfDay::parse`] accepts, plus the
/// forms a spreadsheet displays by default (`9:00:00`, `9:00 AM`).
fn parse_start_field(raw: &str) -> Option<TimeOfDay> {
    let s = raw.trim().to_lowercase();
    let (s, half_day) = if let Some(s) = s.strip_suffix("am") {
        (s.trim_end(), Some(0))
    } else if let Some(s) = s.strip_suffix("pm") {
        (s.trim_end(), Some(12 * 60))
    } else {
        (s.as_str(), None)
    };
    // Seconds say nothing a rundown needs: 9:00:00 is 9:00.
    let hm = match s.match_indices(':').nth(1) {
        Some((i, _)) => &s[..i],
        None => s,
    };
    let time = TimeOfDay::parse(hm)?;
    match half_day {
        None => Some(time),
        // 12 AM is midnight and 12 PM is noon.
        Some(offset) => (60..13 * 60)
            .contains(&time.minutes())
            .then(|| TimeOfDay::from_minutes(time.minutes() % (12 * 60) + offset)),
    }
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

/// Which column holds what.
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
    /// No header: go by position, told by where the first row's duration is.
    fn positional(first: &[String]) -> Self {
        let is_duration = |i: usize| {
            first
                .get(i)
                .is_some_and(|cell| parse_duration_field(cell).is_some())
        };
        let (presenter, duration, notes) = if is_duration(1) && !is_duration(2) {
            (None, 1, 2)
        } else {
            (Some(1), 2, 3)
        };
        Self {
            title: Some(0),
            presenter,
            duration: Some(duration),
            notes: Some(notes),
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

/// The ways a producer might fill in an anchor column; `None` if unclear.
fn parse_bool_field(raw: &str) -> Option<bool> {
    match raw.trim().to_lowercase().as_str() {
        "1" | "y" | "yes" | "true" | "x" | "✓" | "✔" | "anchor" | "fixed" | "hard" => {
            Some(true)
        }
        "" | "0" | "n" | "no" | "false" | "-" | "–" | "—" => Some(false),
        _ => None,
    }
}

/// One spreadsheet row, ready to preview.
#[derive(Debug, Clone, Serialize)]
pub struct ImportedRow {
    pub segment: Segment,
    /// Cells that could not be used as written, and what was done instead.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RundownImport {
    pub rows: Vec<ImportedRow>,
    /// Rows that could not become a segment, with the reason.
    pub skipped: Vec<String>,
}

pub fn import_csv(path: &Path) -> Result<RundownImport, PersistError> {
    let text = String::from_utf8(std::fs::read(path)?).map_err(|_| {
        PersistError::Invalid(
            "This file is not UTF-8 text. In Excel, save it as \"CSV UTF-8\" and import that."
                .into(),
        )
    })?;
    parse_rundown_text(&text)
}

/// Read rundown rows from CSV text or cells copied out of a spreadsheet.
pub fn parse_rundown_text(text: &str) -> Result<RundownImport, PersistError> {
    // Strip a byte-order mark (Excel loves to add one).
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(detect_delimiter(text))
        .from_reader(text.as_bytes());

    let mut out = RundownImport::default();
    let mut cols: Option<Columns> = None;
    for record in reader.records() {
        let record = record?;
        let fields: Vec<String> = record.iter().map(|f| f.trim().to_string()).collect();
        if fields.iter().all(String::is_empty) {
            continue;
        }
        let cols = match cols {
            Some(cols) => cols,
            None => {
                if let Some(mapped) = Columns::from_header(&fields) {
                    cols = Some(mapped);
                    continue;
                }
                *cols.insert(Columns::positional(&fields))
            }
        };
        let cell = |idx: Option<usize>| idx.and_then(|i| fields.get(i)).map_or("", String::as_str);
        let title = cell(cols.title);
        if title.is_empty() {
            let line = record.position().map_or(0, |p| p.line());
            out.skipped.push(format!("Line {line} has no title."));
            continue;
        }

        let mut problems = Vec::new();
        let raw = cell(cols.duration);
        let duration = parse_duration_field(raw).unwrap_or_else(|| {
            let fallback = format_duration(FALLBACK_DURATION);
            problems.push(if raw.is_empty() {
                format!("No duration, so {fallback} was used.")
            } else {
                format!("Duration \"{raw}\" was not understood, so {fallback} was used.")
            });
            FALLBACK_DURATION
        });
        let mut seg = Segment::new(title, duration);
        seg.presenter = cell(cols.presenter).to_string();
        seg.notes = cell(cols.notes).to_string();
        // Never the duration parser (see the module note: "09:00" as a
        // duration is nine minutes).
        let raw = cell(cols.start);
        seg.scheduled_start = parse_start_field(raw);
        if seg.scheduled_start.is_none() && !raw.is_empty() {
            problems.push(format!(
                "Start \"{raw}\" was not understood, so it was left out."
            ));
        }
        let raw = cell(cols.anchor);
        match parse_bool_field(raw) {
            Some(true) if seg.scheduled_start.is_some() => seg.anchor = true,
            Some(true) => {
                problems.push("A hard anchor needs a start time, so it was not anchored.".into());
            }
            Some(false) => {}
            None => problems.push(format!(
                "Anchor \"{raw}\" was not understood, so it was not anchored."
            )),
        }
        out.rows.push(ImportedRow {
            segment: seg,
            problems,
        });
    }
    Ok(out)
}

/// The separator used by the first line that has one outside quotes. Pasted
/// cells are tab-separated; Excel writes `;` where `,` is the decimal mark.
fn detect_delimiter(text: &str) -> u8 {
    for line in text.lines() {
        let (mut tabs, mut semicolons, mut commas) = (0, 0, 0);
        let mut quoted = false;
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                '\t' if !quoted => tabs += 1,
                ';' if !quoted => semicolons += 1,
                ',' if !quoted => commas += 1,
                _ => {}
            }
        }
        if tabs > 0 {
            return b'\t';
        }
        if semicolons + commas > 0 {
            return if semicolons > commas { b';' } else { b',' };
        }
    }
    b','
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
            // The plan, not what a late show made of it.
            &format_duration(seg.baseline()),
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

    /// Import a file and keep just the segments.
    fn read(path: &Path) -> Rundown {
        let segments = import_csv(path)
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.segment)
            .collect();
        Rundown { segments }
    }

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
            ("45 min", 45 * 60),
            ("1 hr 30 mins", 5400),
            ("5 min.", 300),
            ("05:00.0", 300),
            ("0", 0),
        ];
        for (raw, want) in cases {
            assert_eq!(
                parse_duration_field(raw),
                Some(Duration::from_secs(want)),
                "parsing {raw:?}"
            );
        }
        assert_eq!(parse_duration_field(""), None);
        for bad in [
            "abc",
            "-5",
            "-5:00",
            "5:00 PM",
            "min",
            "5 parsecs",
            "1:2:3:4",
            "99999999999999999999:00",
            "nan",
        ] {
            assert_eq!(parse_duration_field(bad), None, "parsing {bad:?}");
        }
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

        let rundown = read(&path);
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

        let r = read(&path);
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
        let r = read(&path);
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
        let r = read(&path);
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
        let back = read(&path);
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
        let back = read(&path);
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
    fn export_keeps_the_plan_a_late_show_was_cut_from() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut.csv");
        let mut seg = Segment::new("Panel", Duration::from_secs(2400));
        seg.cut_to(Duration::from_secs(1680));
        export_csv(
            &path,
            &Rundown {
                segments: vec![seg],
            },
        )
        .unwrap();
        assert_eq!(read(&path).segments[0].planned, Duration::from_secs(2400));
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
        let back = read(&path);
        assert_eq!(back.segments[0].scheduled_start, Some(late));
    }

    fn paste(text: &str) -> RundownImport {
        parse_rundown_text(text).unwrap()
    }

    #[test]
    fn cells_pasted_from_a_spreadsheet() {
        let import = paste(
            "Start\tTitle\tPresenter\tDuration\tAnchor\n\
             9:00:00 AM\tWelcome, all\tAlex\t10 min\t\n\
             \t\t\t\t\n\
             1:30 PM\t\"Two\nlines\"\t\t1:00:00\tx\n",
        );
        assert!(import.skipped.is_empty());
        let [a, b] = import.rows.as_slice() else {
            panic!("{import:?}")
        };
        assert_eq!(a.segment.title, "Welcome, all");
        assert_eq!(a.segment.planned, Duration::from_secs(600));
        assert_eq!(a.segment.scheduled_start, TimeOfDay::parse("9:00"));
        assert_eq!(b.segment.title, "Two\nlines");
        assert_eq!(b.segment.scheduled_start, TimeOfDay::parse("13:30"));
        assert!(b.segment.anchor);
        assert!(a.problems.is_empty() && b.problems.is_empty());
    }

    #[test]
    fn the_separator_is_told_by_what_is_outside_quotes() {
        assert_eq!(detect_delimiter("\"a,b,c\";5;x"), b';');
        assert_eq!(detect_delimiter("Hello, all\t5"), b'\t');
        assert_eq!(detect_delimiter("My show\n\na;b,c;d"), b';');
        assert_eq!(detect_delimiter("a,b;c"), b',');
        assert_eq!(detect_delimiter("just a title"), b',');
    }

    #[test]
    fn a_headerless_row_may_put_the_duration_second() {
        let import = paste("Welcome\t5:00\tmic check\nKeynote\t45\t\n");
        assert_eq!(import.rows[0].segment.planned, Duration::from_secs(300));
        assert_eq!(import.rows[0].segment.notes, "mic check");
        assert_eq!(import.rows[0].segment.presenter, "");
        assert_eq!(import.rows[1].segment.planned, Duration::from_secs(2700));
    }

    #[test]
    fn nothing_is_guessed_silently() {
        let import = paste(
            "Title,Duration,Start,Anchor\n\
             Panel,soon,later,\n\
             Lunch,,,yes\n\
             ,15,,\n\
             News,5,9:00,locked\n\
             Hit,5,9:05,✓\n",
        );
        assert_eq!(
            import.rows[0].problems,
            [
                "Duration \"soon\" was not understood, so 10:00 was used.",
                "Start \"later\" was not understood, so it was left out.",
            ]
        );
        assert_eq!(
            import.rows[1].problems,
            [
                "No duration, so 10:00 was used.",
                "A hard anchor needs a start time, so it was not anchored.",
            ]
        );
        assert_eq!(
            import.rows[2].problems,
            ["Anchor \"locked\" was not understood, so it was not anchored."]
        );
        assert!(import.rows[3].segment.anchor && import.rows[3].problems.is_empty());
        assert_eq!(import.skipped, ["Line 4 has no title."]);
    }

    #[test]
    fn start_cells_accept_what_spreadsheets_display() {
        for (raw, want) in [
            ("9:00 AM", "09:00"),
            ("12:15 am", "00:15"),
            ("12:00 PM", "12:00"),
            ("1:05pm", "13:05"),
            ("09:30:00", "09:30"),
            ("26:30", "26:30"),
        ] {
            assert_eq!(parse_start_field(raw), TimeOfDay::parse(want), "{raw:?}");
        }
        for bad in ["", "13:00 PM", "0:30 AM", "noon", "9 AM", "am"] {
            assert_eq!(parse_start_field(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_file_in_another_encoding_says_how_to_fix_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latin1.csv");
        std::fs::write(&path, b"Caf\xe9,5\n").unwrap();
        let err = import_csv(&path).unwrap_err().to_string();
        assert!(err.contains("CSV UTF-8"), "{err}");
    }
}
