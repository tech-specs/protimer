//! Show log export: planned vs actual per segment, from the run ledger.
//!
//! One row per ledger run (repeats included, since the ledger is history),
//! plus a final total row over the effective runs. Every text cell is
//! formula-neutralized because titles come from imported files.

use crate::csv_io::format_duration;
use crate::guard::{check_export_target, neutralize_cell};
use crate::PersistError;
use protimer_core::ledger::effective_actuals;
use protimer_core::{RunOutcome, SegmentRun};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowLogRow {
    pub title: String,
    pub planned: Duration,
    pub actual: Duration,
    /// actual minus planned in whole seconds; positive = ran long.
    pub over_s: i64,
    pub outcome: &'static str,
}

fn outcome_name(o: RunOutcome) -> &'static str {
    match o {
        RunOutcome::Live => "live",
        RunOutcome::Completed => "completed",
        RunOutcome::Abandoned => "abandoned",
        RunOutcome::Skipped => "skipped",
    }
}

fn signed(secs: i64) -> String {
    let sign = if secs < 0 { "-" } else { "+" };
    format!(
        "{sign}{}",
        format_duration(Duration::from_secs(secs.unsigned_abs()))
    )
}

pub fn show_log_rows(ledger: &[SegmentRun]) -> Vec<ShowLogRow> {
    ledger
        .iter()
        .map(|r| ShowLogRow {
            title: r.title.clone(),
            planned: r.planned,
            actual: r.actual,
            over_s: r.actual.as_secs() as i64 - r.planned.as_secs() as i64,
            outcome: outcome_name(r.outcome),
        })
        .collect()
}

/// Write the planned-vs-actual show log as CSV.
pub fn export_show_log(path: &Path, ledger: &[SegmentRun]) -> Result<(), PersistError> {
    check_export_target(path)?;
    let mut w = csv::Writer::from_path(path)?;
    w.write_record(["title", "planned", "actual", "over_under", "outcome"])?;
    for row in show_log_rows(ledger) {
        // The signed delta starts with + or -, so it is written as a plain
        // text token with a leading apostrophe like any other risky cell.
        w.write_record([
            neutralize_cell(&row.title).as_str(),
            &format_duration(row.planned),
            &format_duration(row.actual),
            &neutralize_cell(&signed(row.over_s)),
            row.outcome,
        ])?;
    }
    let eff = effective_actuals(ledger);
    let completed = eff.iter().filter(|r| r.outcome == RunOutcome::Completed);
    let (planned, actual) = completed.fold((0u64, 0u64), |(p, a), r| {
        (p + r.planned.as_secs(), a + r.actual.as_secs())
    });
    w.write_record([
        "TOTAL (completed, latest run per segment)",
        &format_duration(Duration::from_secs(planned)),
        &format_duration(Duration::from_secs(actual)),
        &neutralize_cell(&signed(actual as i64 - planned as i64)),
        "",
    ])?;
    w.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use protimer_core::{RunId, SegmentId};

    fn run(title: &str, planned: u64, actual: u64, outcome: RunOutcome) -> SegmentRun {
        SegmentRun {
            run_id: RunId::new(),
            segment_id: SegmentId::new(),
            title: title.into(),
            planned: Duration::from_secs(planned),
            actual: Duration::from_secs(actual),
            outcome,
            started_wall_ms: 0,
            ended_wall_ms: None,
        }
    }

    #[test]
    fn exports_planned_vs_actual_and_neutralizes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.csv");
        let ledger = vec![
            run("Keynote", 600, 720, RunOutcome::Completed),
            run("=HYPERLINK(\"http://x\")", 300, 240, RunOutcome::Completed),
            run("Skipped bit", 120, 0, RunOutcome::Skipped),
        ];
        export_show_log(&path, &ledger).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut rdr = csv::Reader::from_reader(text.as_bytes());
        let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
        assert_eq!(&rows[0][0], "Keynote");
        assert_eq!(&rows[0][3], "'+2:00");
        assert!(rows[1][0].starts_with("'="));
        assert_eq!(&rows[1][3], "'-1:00");
        assert_eq!(&rows[2][4], "skipped");
        assert_eq!(&rows[3][1], "15:00");
        assert_eq!(&rows[3][2], "16:00");
        for r in &rows {
            for cell in r.iter() {
                assert!(
                    !cell.starts_with(['=', '+', '-', '@', '\t', '\r']),
                    "unneutralized cell {cell:?}"
                );
            }
        }
    }
}
