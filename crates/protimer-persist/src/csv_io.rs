//! CSV rundown interchange. Producers live in Excel/Sheets; this is the
//! bridge. Columns: title, presenter, duration, notes (header optional,
//! extra columns ignored).

use crate::PersistError;
use protimer_core::{Rundown, Segment};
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

fn looks_like_header(fields: &[String]) -> bool {
    fields
        .first()
        .map(|f| {
            let f = f.trim().to_lowercase();
            f == "title" || f == "segment" || f == "name" || f == "item"
        })
        .unwrap_or(false)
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
    for record in reader.records() {
        let record = record?;
        let fields: Vec<String> = record.iter().map(|f| f.to_string()).collect();
        if first {
            first = false;
            if looks_like_header(&fields) {
                continue;
            }
        }
        let title = fields.first().map(|s| s.trim()).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        let presenter = fields.get(1).map(|s| s.trim()).unwrap_or("");
        let duration = fields
            .get(2)
            .and_then(|s| parse_duration_field(s))
            .unwrap_or(Duration::from_secs(600));
        let notes = fields.get(3).map(|s| s.trim()).unwrap_or("");
        let mut seg = Segment::new(title, duration);
        seg.presenter = presenter.to_string();
        seg.notes = notes.to_string();
        segments.push(seg);
    }
    Ok(Rundown { segments })
}

pub fn export_csv(path: &Path, rundown: &Rundown) -> Result<(), PersistError> {
    let mut writer = csv::Writer::from_path(path)?;
    writer.write_record(["title", "presenter", "duration", "notes"])?;
    for seg in &rundown.segments {
        writer.write_record([
            seg.title.as_str(),
            seg.presenter.as_str(),
            &format_duration(seg.planned),
            seg.notes.as_str(),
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
}
