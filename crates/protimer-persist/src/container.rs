//! The `.ptshow` project container: a zip holding `project.json`,
//! `layouts/*.json`, and `assets/*`. Zip (not JSON+base64) so logos don't pay
//! a base64 tax, the file stays inspectable (rename to .zip), and it remains
//! one portable document.

use crate::{Assets, PersistError};
use protimer_core::{Layout, Project};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Default)]
pub struct ProjectBundle {
    pub project: Project,
    pub assets: Assets,
}

/// Shadow of `Project` written to `project.json` with layouts split out into
/// their own zip entries for inspectability.
#[derive(serde::Serialize, serde::Deserialize)]
struct ProjectManifest {
    #[serde(flatten)]
    project: Project,
}

pub fn save_project(path: &Path, bundle: &ProjectBundle) -> Result<(), PersistError> {
    let tmp = path.with_extension("ptshow.tmp");
    {
        let file = File::create(&tmp)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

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
        let stored = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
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

pub fn load_project(path: &Path) -> Result<ProjectBundle, PersistError> {
    let file = File::open(path)?;
    let mut zip = zip::ZipArchive::new(file)?;

    let mut project: Option<Project> = None;
    let mut layouts: Vec<Layout> = Vec::new();
    let mut assets: Assets = Assets::new();

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name().to_string();
        if name == "project.json" {
            let mut s = String::new();
            entry.read_to_string(&mut s)?;
            project = Some(serde_json::from_str(&s)?);
        } else if name.starts_with("layouts/") && name.ends_with(".json") {
            let mut s = String::new();
            entry.read_to_string(&mut s)?;
            layouts.push(serde_json::from_str(&s)?);
        } else if let Some(id) = name.strip_prefix("assets/") {
            if !id.is_empty() && !id.contains('/') {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                assets.insert(id.to_string(), bytes);
            }
        }
    }

    let mut project =
        project.ok_or_else(|| PersistError::Invalid("missing project.json".into()))?;
    project.layouts = layouts;
    Ok(ProjectBundle { project, assets })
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
    use protimer_core::{Segment, SegmentId};
    use std::time::Duration;

    #[test]
    fn round_trip_with_assets_and_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("show.ptshow");

        let mut bundle = ProjectBundle::default();
        bundle.project.meta.name = "Round Trip".into();
        let mut seg = Segment::new("Opening", Duration::from_secs(300));
        seg.id = SegmentId::new();
        bundle.project.rundown.segments.push(seg);
        let mut layout = protimer_core::Layout::builtins().remove(0);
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
        let path = dir.path().join("bad.ptshow");
        std::fs::write(&path, b"this is not a zip file at all").unwrap();
        assert!(load_project(&path).is_err());
    }

    #[test]
    fn zip_missing_manifest_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.ptshow");
        let file = File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("readme.txt", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"nothing here").unwrap();
        zip.finish().unwrap();
        let err = load_project(&path).unwrap_err();
        assert!(err.to_string().contains("project.json"));
    }
}
