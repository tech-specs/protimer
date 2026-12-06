//! Hostile-file guards shared by every importer and exporter.
//!
//! Every rundown file is treated as untrusted: it may come from an email
//! attachment or a shared drive. Importers read through [`read_bounded`],
//! which refuses symlinks, devices, FIFOs and anything over
//! [`MAX_IMPORT_BYTES`] before a single byte is parsed. Exporters pass every
//! text cell through [`neutralize_cell`] so a title like `=HYPERLINK(...)`
//! cannot execute as a formula when the file is opened in a spreadsheet.

use crate::PersistError;
use std::io::Read;
use std::path::Path;

/// Largest rundown file accepted (4 MiB is thousands of rows).
pub const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024;
/// Most segments a single import may produce.
pub const MAX_SEGMENTS: usize = 5000;
/// Longest single text field kept (title, presenter, notes).
pub const MAX_FIELD_CHARS: usize = 4096;

/// Read an import file with size and file-type limits.
///
/// Refuses: symlinks (no following a link out of the chosen folder),
/// non-regular files (devices, FIFOs, directories), and files larger than
/// `MAX_IMPORT_BYTES`. The length is re-checked while reading so a file that
/// grows after `stat` cannot slip past the limit.
pub fn read_bounded(path: &Path) -> Result<Vec<u8>, PersistError> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(PersistError::Invalid("refusing to import a symlink".into()));
    }
    if !meta.is_file() {
        return Err(PersistError::Invalid(
            "refusing to import something that is not a regular file".into(),
        ));
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(too_big());
    }
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_IMPORT_BYTES {
        return Err(too_big());
    }
    Ok(buf)
}

fn too_big() -> PersistError {
    PersistError::Invalid(format!(
        "file is larger than the {} MiB import limit",
        MAX_IMPORT_BYTES / (1024 * 1024)
    ))
}

/// Refuse to export over a symlink (it could point anywhere on disk).
pub fn check_export_target(path: &Path) -> Result<(), PersistError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(PersistError::Invalid(
            "refusing to export over a symlink".into(),
        )),
        Ok(m) if !m.is_file() => Err(PersistError::Invalid(
            "refusing to export over something that is not a regular file".into(),
        )),
        _ => Ok(()),
    }
}

/// Trim and cap a text field at `MAX_FIELD_CHARS` characters.
pub fn clamp_field(raw: &str) -> String {
    raw.trim().chars().take(MAX_FIELD_CHARS).collect()
}

/// Characters that make a spreadsheet treat a cell as a formula.
const FORMULA_LEAD: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// Neutralize CSV formula injection: a cell starting with `= + - @`, tab or
/// CR gets a leading apostrophe, which spreadsheets show as plain text.
pub fn neutralize_cell(cell: &str) -> String {
    if cell.starts_with(FORMULA_LEAD) {
        format!("'{cell}")
    } else {
        cell.to_string()
    }
}

/// Undo [`neutralize_cell`] on import so an export/import round trip is
/// lossless. Only strips the apostrophe when it guards a formula lead.
pub fn unneutralize_cell(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if rest.starts_with(FORMULA_LEAD) => rest,
        _ => cell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutralizes_every_formula_lead() {
        for lead in ["=1+1", "+1", "-1", "@SUM(A1)", "\tx", "\rx"] {
            let n = neutralize_cell(lead);
            assert!(n.starts_with('\''), "{lead:?}");
            assert_eq!(unneutralize_cell(&n), lead);
        }
        assert_eq!(neutralize_cell("Keynote"), "Keynote");
        assert_eq!(unneutralize_cell("'quoted"), "'quoted");
    }

    #[test]
    fn rejects_oversize_and_non_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.csv");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_IMPORT_BYTES + 1).unwrap();
        assert!(read_bounded(&big).is_err());
        assert!(read_bounded(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_both_ways() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.csv");
        std::fs::write(&real, "a,b\n").unwrap();
        let link = dir.path().join("link.csv");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(read_bounded(&link).is_err());
        assert!(check_export_target(&link).is_err());
        assert!(check_export_target(&dir.path().join("new.csv")).is_ok());
    }

    #[test]
    fn clamps_fields() {
        let long = "x".repeat(MAX_FIELD_CHARS + 50);
        assert_eq!(clamp_field(&long).chars().count(), MAX_FIELD_CHARS);
    }
}
