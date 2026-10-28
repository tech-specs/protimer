//! Malicious fixture tests for rundown import/export. No network, no
//! files outside a temp dir.

use protimer_core::{Rundown, Segment};
use protimer_persist::guard::{MAX_IMPORT_BYTES, MAX_SEGMENTS};
use protimer_persist::{export_csv, import_csv, import_ics};
use std::path::PathBuf;
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hostile")
        .join(name)
}

#[test]
fn formula_cells_are_neutralized_on_export_and_restored_on_import() {
    let r = import_csv(&fixture("formula.csv")).unwrap();
    assert_eq!(r.segments[0].title, "=cmd|\"/c calc\"!A1");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.csv");
    export_csv(&out, &r).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    let mut rdr = csv::Reader::from_reader(text.as_bytes());
    for rec in rdr.records() {
        for cell in rec.unwrap().iter() {
            assert!(
                !cell.starts_with(['=', '+', '-', '@', '\t', '\r']),
                "unneutralized {cell:?}"
            );
        }
    }
    let back = import_csv(&out).unwrap();
    assert_eq!(back.segments[0].title, r.segments[0].title);
    assert_eq!(back.segments[0].presenter, "@SUM(1+1)");
}

#[test]
fn oversize_csv_and_ics_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["big.csv", "big.ics"] {
        let p = dir.path().join(name);
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_IMPORT_BYTES + 1).unwrap();
        assert!(import_csv(&p).is_err() || name.ends_with("ics"));
        assert!(import_ics(&p).is_err() || name.ends_with("csv"));
    }
}

#[test]
fn too_many_rows_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("rows.csv");
    let body: String = (0..=MAX_SEGMENTS).map(|i| format!("s{i},,1,\n")).collect();
    std::fs::write(&p, body).unwrap();
    assert!(import_csv(&p).is_err());
}

#[test]
fn traversal_style_names_do_not_escape_and_symlinks_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    // A path that walks out of the chosen folder simply does not exist here,
    // and importers never join or resolve names from file content.
    let p = dir.path().join("../../../../etc/passwd-does-not-exist.csv");
    assert!(import_csv(&p).is_err());
    #[cfg(unix)]
    {
        let target = dir.path().join("t.csv");
        std::fs::write(&target, "a,,1,\n").unwrap();
        let link = dir.path().join("l.csv");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(import_csv(&link).is_err());
        assert!(import_ics(&link).is_err());
        let r = Rundown {
            segments: vec![Segment::new("x", Duration::from_secs(1))],
        };
        assert!(export_csv(&link, &r).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "a,,1,\n");
    }
}

#[test]
fn binary_garbage_does_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("garbage.ics");
    let mut bytes = Vec::new();
    let mut x: u32 = 0x1234_5678;
    for _ in 0..200_000 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        bytes.push((x & 0xff) as u8);
    }
    std::fs::write(&p, &bytes).unwrap();
    let _ = import_ics(&p);
    let q = dir.path().join("garbage.csv");
    std::fs::write(&q, &bytes).unwrap();
    let _ = import_csv(&q);
}
