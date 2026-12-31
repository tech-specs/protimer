//! The `.hardout` project container: a zip holding `project.json`,
//! `layouts/*.json`, and `assets/*`. Zip (not JSON+base64) so logos don't pay
//! a base64 tax, the file stays inspectable (rename to .zip), and it remains
//! one portable document.

use crate::{Assets, PersistError};
use hardout_core::{Layout, Project};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Default)]
pub struct ProjectBundle {
    pub project: Project,
    pub assets: Assets,
}

pub fn save_project(path: &Path, bundle: &ProjectBundle) -> Result<(), PersistError> {
    let tmp = path.with_extension("hardout.tmp");
    {
        let file = File::create(&tmp)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        // project.json carries everything except user layouts (split out below).
        let mut manifest = bundle.project.clone();
        let layouts = std::mem::take(&mut manifest.layouts);
        zip.start_file("project.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;

        for layout in &layouts {
            zip.start_file(format!("layouts/{}.json", sanitize(&layout.id)), opts)?;
            zip.write_all(serde_json::to_string_pretty(layout)?.as_bytes())?;
        }

        // Assets are already compressed image formats; store raw.
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (id, bytes) in &bundle.assets {
            zip.start_file(format!("assets/{}", sanitize(id)), stored)?;
            zip.write_all(bytes)?;
        }
        let mut file = zip.finish()?;
        file.flush()?;
        file.sync_all()?;
    }
    // Atomic replace: a crash mid-save can never corrupt the previous file.
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Caps applied when opening a `.hardout`, so a hostile or corrupt file (zip
/// bomb, millions of entries) fails cleanly instead of exhausting memory.
#[derive(Debug, Clone, Copy)]
pub struct LoadLimits {
    /// Maximum number of entries in the archive.
    pub max_entries: usize,
    /// Maximum total bytes decompressed across all entries that are read.
    pub max_total_uncompressed: u64,
}

impl Default for LoadLimits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_total_uncompressed: 1024 * 1024 * 1024, // 1 GiB
        }
    }
}

pub fn load_project(path: &Path) -> Result<ProjectBundle, PersistError> {
    load_project_with_limits(path, LoadLimits::default())
}

pub fn load_project_with_limits(
    path: &Path,
    limits: LoadLimits,
) -> Result<ProjectBundle, PersistError> {
    let file = File::open(path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    if zip.len() > limits.max_entries {
        return Err(PersistError::Invalid(format!(
            "project has {} entries (limit {})",
            zip.len(),
            limits.max_entries
        )));
    }
    let mut remaining = limits.max_total_uncompressed;

    let mut project: Option<Project> = None;
    let mut layouts: Vec<Layout> = Vec::new();
    let mut assets: Assets = Assets::new();

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.to_string();
        if name == "project.json" {
            let s = read_text(&mut entry, &mut remaining)?;
            project = Some(serde_json::from_str(&s)?);
        } else if name.starts_with("layouts/") && name.ends_with(".json") {
            let s = read_text(&mut entry, &mut remaining)?;
            layouts.push(serde_json::from_str(&s)?);
        } else if let Some(id) = name.strip_prefix("assets/") {
            if !id.is_empty() && !id.contains('/') {
                let bytes = read_capped(&mut entry, &mut remaining)?;
                assets.insert(id.to_string(), bytes);
            }
        }
    }

    let mut project =
        project.ok_or_else(|| PersistError::Invalid("missing project.json".into()))?;
    project.layouts = layouts;
    Ok(ProjectBundle { project, assets })
}

/// Read an entry, counting actual decompressed bytes (not the header's
/// claimed size) against the shared budget.
fn read_capped(entry: &mut impl Read, remaining: &mut u64) -> Result<Vec<u8>, PersistError> {
    let mut bytes = Vec::new();
    let n = entry.take(*remaining + 1).read_to_end(&mut bytes)? as u64;
    if n > *remaining {
        return Err(PersistError::Invalid(
            "project exceeds the uncompressed size limit".into(),
        ));
    }
    *remaining -= n;
    Ok(bytes)
}

fn read_text(entry: &mut impl Read, remaining: &mut u64) -> Result<String, PersistError> {
    let bytes = read_capped(entry, remaining)?;
    String::from_utf8(bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e).into())
}

/// Zip entry names come from user-controlled ids; keep them flat and safe.
fn sanitize(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hardout_core::{Segment, SegmentId};
    use std::time::Duration;

    #[test]
    fn round_trip_with_assets_and_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("show.hardout");

        let mut bundle = ProjectBundle::default();
        bundle.project.meta.name = "Round Trip".into();
        let mut seg = Segment::new("Opening", Duration::from_secs(300));
        seg.id = SegmentId::new();
        bundle.project.rundown.segments.push(seg);
        let mut layout = hardout_core::Layout::builtins().remove(0);
        layout.id = "user.custom".into();
        bundle.project.layouts.push(layout);
        bundle
            .assets
            .insert("logo-main.png".into(), vec![0x89, 0x50, 0x4e, 0x47]);

        save_project(&path, &bundle).unwrap();
        let loaded = load_project(&path).unwrap();
        assert_eq!(loaded.project.meta.name, "Round Trip");
        assert_eq!(loaded.project.rundown.segments.len(), 1);
        assert_eq!(loaded.project.layouts.len(), 1);
        assert_eq!(loaded.project.layouts[0].id, "user.custom");
        assert_eq!(
            loaded.assets.get("logo-main.png").unwrap(),
            &vec![0x89, 0x50, 0x4e, 0x47]
        );
    }

    #[test]
    fn corrupted_file_errors_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.hardout");
        std::fs::write(&path, b"this is not a zip file at all").unwrap();
        assert!(load_project(&path).is_err());
    }

    #[test]
    fn zip_missing_manifest_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.hardout");
        let file = File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("readme.txt", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"nothing here").unwrap();
        zip.finish().unwrap();
        let err = load_project(&path).unwrap_err();
        assert!(err.to_string().contains("project.json"));
    }

    fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn rejects_archive_over_uncompressed_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bomb.hardout");
        // 4 MiB of zeros deflates to a few KiB: a small zip bomb.
        let manifest = serde_json::to_vec(&Project::default()).unwrap();
        write_zip(
            &path,
            &[
                ("project.json", manifest),
                ("assets/big.bin", vec![0u8; 4 << 20]),
            ],
        );
        let limits = LoadLimits {
            max_entries: 100,
            max_total_uncompressed: 1 << 20,
        };
        let err = load_project_with_limits(&path, limits).unwrap_err();
        assert!(err.to_string().contains("size limit"), "{err}");
        // Default limits accept it.
        assert!(load_project(&path).is_ok());
    }

    #[test]
    fn rejects_archive_over_entry_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.hardout");
        let manifest = serde_json::to_vec(&Project::default()).unwrap();
        let mut entries = vec![("project.json", manifest)];
        let names: Vec<String> = (0..20).map(|i| format!("assets/a{i}")).collect();
        for n in &names {
            entries.push((n.as_str(), vec![1]));
        }
        write_zip(&path, &entries);
        let limits = LoadLimits {
            max_entries: 10,
            max_total_uncompressed: 1 << 20,
        };
        let err = load_project_with_limits(&path, limits).unwrap_err();
        assert!(err.to_string().contains("entries"), "{err}");
    }
}
