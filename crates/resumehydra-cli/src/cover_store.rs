//! Local on-disk store for the cover letter builder.
//!
//! The builder keeps one working cover letter in
//! `<data_dir>/cover_letter.json`. The file name is fixed, so a cover letter
//! id can never change the path.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use resumehydra_core::cover::{self, CoverLetter, COVER_FORMAT_VERSION};

fn cover_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cover_letter.json")
}

/// Load the saved cover letter. A missing file returns `Ok(None)`.
pub fn load(data_dir: &Path) -> Result<Option<CoverLetter>, String> {
    let path = cover_path(data_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read the cover letter: {e}")),
    };
    let mut doc: CoverLetter = serde_json::from_str(&text)
        .map_err(|e| format!("cannot read the cover letter: {e}"))?;
    if doc.format_version > COVER_FORMAT_VERSION {
        return Err(format!(
            "The cover letter file uses format version {} but this version of ResumeHydra supports up to {}. Update ResumeHydra to open it.",
            doc.format_version, COVER_FORMAT_VERSION
        ));
    }
    cover::normalize(&mut doc);
    Ok(Some(doc))
}

/// Save the working cover letter. Assigns defaults for a new document and
/// writes atomically so a failed write cannot leave a broken file.
pub fn save(data_dir: &Path, mut doc: CoverLetter) -> Result<CoverLetter, String> {
    cover::normalize(&mut doc);
    doc.format_version = COVER_FORMAT_VERSION;
    if doc.id.trim().is_empty() {
        doc.id = resumehydra_core::new_id();
    }
    doc.updated_at = resumehydra_core::now_rfc3339();
    if doc.title.trim().is_empty() {
        let label = [&doc.company_name, &doc.job_title, &doc.full_name]
            .iter()
            .map(|value| value.trim())
            .find(|value| !value.is_empty())
            .unwrap_or("Untitled");
        doc.title = format!("Cover letter - {label}");
    }
    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("cannot write the cover letter: {e}"))?;
    atomic_write(&cover_path(data_dir), text.as_bytes())?;
    Ok(doc)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "target path has no parent folder".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create the data folder: {e}"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "target path has no file name".to_string())?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(".{name}.tmp-{}-{nanos}", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("cannot write {name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "resumehydra-cover-store-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn missing_file_returns_none() {
        let root = temp_root("missing");
        assert!(load(&root).unwrap().is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_then_load_round_trip_with_defaults() {
        let root = temp_root("roundtrip");
        let mut doc = cover::new_cover_letter();
        doc.company_name = "Acme Widgets".into();
        doc.job_title = "Support Specialist".into();
        doc.why_company = "I like useful tools.".into();

        let saved = save(&root, doc).unwrap();
        assert!(!saved.id.is_empty());
        assert!(!saved.updated_at.is_empty());
        assert_eq!(saved.title, "Cover letter - Acme Widgets");

        let loaded = load(&root).unwrap().expect("saved cover letter");
        assert_eq!(loaded, saved);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_keeps_existing_id_and_title() {
        let root = temp_root("keep");
        let mut doc = cover::new_cover_letter();
        doc.id = "my-letter".into();
        doc.title = "Acme application".into();
        doc.full_name = "Alex Sample".into();
        let saved = save(&root, doc.clone()).unwrap();
        assert_eq!(saved.id, "my-letter");
        assert_eq!(saved.title, "Acme application");
        assert_eq!(saved.format_version, COVER_FORMAT_VERSION);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn newer_format_version_is_refused() {
        let root = temp_root("future");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            cover_path(&root),
            r#"{"format_version":99,"template":"classic"}"#,
        )
        .unwrap();
        let error = load(&root).unwrap_err();
        assert!(error.contains("Update ResumeHydra"), "unexpected: {error}");
        let _ = fs::remove_dir_all(&root);
    }
}
