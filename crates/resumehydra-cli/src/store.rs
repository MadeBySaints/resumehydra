//! Local on-disk resume store.
//!
//! Everything stays on this computer: one JSON file per resume under
//! `<data_dir>/resumes/`, plus the previous file kept under
//! `<data_dir>/history/<id>/` each time a resume is overwritten.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

use resumehydra_core::model::{ResumeDocument, FORMAT_VERSION};
use resumehydra_core::version;

/// How many old copies of one resume are kept.
const HISTORY_LIMIT: usize = 30;

/// Short info about one saved resume, for the sidebar list.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DocumentSummary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub name: String,
}

/// The local data folder.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// Resume ids become file names, so only safe ASCII is allowed.
pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 {
        return Err("resume id must be 1 to 64 characters".into());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("resume id can only use letters, digits, '-' and '_'".into());
    }
    Ok(())
}

/// Where resumes live when the user does not pass a folder.
/// `RESUMESHYDRA_DATA_DIR` wins. Otherwise the normal per-user data folder.
pub fn default_data_dir() -> PathBuf {
    if let Ok(value) = std::env::var("RESUMESHYDRA_DATA_DIR") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if cfg!(target_os = "windows") {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("ResumeHydra");
            }
        }
    } else if cfg!(target_os = "macos") {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("ResumeHydra");
            }
        }
    } else {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("resumehydra");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("resumehydra");
            }
        }
    }
    PathBuf::from(".resumehydra")
}

impl Store {
    /// Open (and create) a data folder.
    pub fn open(root: PathBuf) -> Result<Store, String> {
        let store = Store { root };
        fs::create_dir_all(store.resumes_dir())
            .map_err(|e| format!("cannot create the data folder: {e}"))?;
        fs::create_dir_all(store.root.join("history"))
            .map_err(|e| format!("cannot create the history folder: {e}"))?;
        Ok(store)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resumes_dir(&self) -> PathBuf {
        self.root.join("resumes")
    }

    fn resume_path(&self, id: &str) -> PathBuf {
        self.resumes_dir().join(format!("{id}.json"))
    }

    fn history_dir(&self, id: &str) -> PathBuf {
        self.root.join("history").join(id)
    }

    /// True when a resume with this id is saved.
    pub fn exists(&self, id: &str) -> bool {
        validate_id(id).is_ok() && self.resume_path(id).is_file()
    }

    /// List all readable resumes, newest first. Broken files are skipped.
    pub fn list(&self) -> Result<Vec<DocumentSummary>, String> {
        let dir = self.resumes_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => return Err(format!("cannot read the resumes folder: {e}")),
        };
        let mut items: Vec<DocumentSummary> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if validate_id(stem).is_err() {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = version::parse_document_str(&text) else {
                continue;
            };
            items.push(DocumentSummary {
                id: stem.to_string(),
                title: doc.title,
                updated_at: doc.updated_at,
                name: doc.basics.name,
            });
        }
        items.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    /// Load one resume. Older formats are migrated on read.
    pub fn load(&self, id: &str) -> Result<ResumeDocument, String> {
        validate_id(id)?;
        let path = self.resume_path(id);
        let text = fs::read_to_string(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("resume not found: {id}"),
            _ => format!("cannot read resume {id}: {e}"),
        })?;
        let mut doc = version::parse_document_str(&text).map_err(|e| e.to_string())?;
        doc.id = id.to_string();
        Ok(doc)
    }

    /// Save a resume (create or overwrite). Before an existing file is
    /// overwritten, its old content is copied into the history folder.
    pub fn save(&self, mut doc: ResumeDocument) -> Result<ResumeDocument, String> {
        if doc.id.trim().is_empty() {
            doc.id = resumehydra_core::new_id();
        }
        validate_id(&doc.id)?;

        let path = self.resume_path(&doc.id);
        if path.is_file() {
            self.snapshot(&doc.id)?;
        }

        doc.format_version = FORMAT_VERSION;
        doc.updated_at = resumehydra_core::now_rfc3339();
        if doc.title.trim().is_empty() {
            doc.title = if doc.basics.name.trim().is_empty() {
                "Untitled resume".to_string()
            } else {
                doc.basics.name.trim().to_string()
            };
        }

        let text = version::to_json_pretty(&doc);
        atomic_write(&path, text.as_bytes())?;
        Ok(doc)
    }

    /// Delete a resume and its history. Fails when the resume is missing.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        validate_id(id)?;
        let path = self.resume_path(id);
        fs::remove_file(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("resume not found: {id}"),
            _ => format!("cannot delete resume {id}: {e}"),
        })?;
        let history = self.history_dir(id);
        if history.is_dir() {
            let _ = fs::remove_dir_all(history);
        }
        Ok(())
    }

    /// Copy the current file into the history folder and prune old copies.
    fn snapshot(&self, id: &str) -> Result<(), String> {
        let source = self.resume_path(id);
        let dir = self.history_dir(id);
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create the history folder: {e}"))?;

        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let mut name = format!("{millis:013}-0000.json");
        let mut n = 0u32;
        while dir.join(&name).exists() {
            n = n.saturating_add(1);
            name = format!("{millis:013}-{n:04}.json");
            if n > 9999 {
                break;
            }
        }
        let bytes = fs::read(&source).map_err(|e| format!("cannot read the old resume: {e}"))?;
        atomic_write(&dir.join(&name), &bytes)?;
        prune_history(&dir);
        Ok(())
    }
}

fn prune_history(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) == Some("json") {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            } else {
                None
            }
        })
        .collect();
    names.sort();
    if names.len() <= HISTORY_LIMIT {
        return;
    }
    let remove_count = names.len() - HISTORY_LIMIT;
    for name in names.into_iter().take(remove_count) {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// Write to a temporary file next to the target, then rename it into place,
/// so a crash never leaves a half-written resume.
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "target path has no parent folder".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("cannot create folder: {e}"))?;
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
    use resumehydra_core::model::ExperienceEntry;

    fn temp_root(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "resumehydra-store-test-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn sample(name: &str) -> ResumeDocument {
        let mut doc = ResumeDocument::new("Sample resume");
        doc.id = "sample-resume".into();
        doc.basics.name = name.into();
        doc.basics.email = "alex@example.com".into();
        doc.summary = "Sample summary.".into();
        doc
    }

    #[test]
    fn validate_id_allows_safe_names_and_rejects_the_rest() {
        assert!(validate_id("alex-sample").is_ok());
        assert!(validate_id("resume_1").is_ok());
        for bad in ["", "../x", "a/b", "a\\b", "a b", "a.b", "ü", &"a".repeat(65)] {
            assert!(validate_id(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn save_create_load_round_trip() {
        let root = temp_root("roundtrip");
        let store = Store::open(root.clone()).unwrap();

        let saved = store.save(sample("Alex Sample")).unwrap();
        assert_eq!(saved.id, "sample-resume");
        assert_eq!(saved.format_version, FORMAT_VERSION);
        assert!(!saved.updated_at.is_empty());
        assert!(root.join("resumes").join("sample-resume.json").is_file());

        let loaded = store.load("sample-resume").unwrap();
        assert_eq!(loaded, saved);
        assert!(store.exists("sample-resume"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_assigns_id_and_title_when_missing() {
        let root = temp_root("assign");
        let store = Store::open(root.clone()).unwrap();

        let mut doc = ResumeDocument::new("");
        doc.id.clear();
        doc.title.clear();
        doc.basics.name = "Alex Sample".into();
        let saved = store.save(doc.clone()).unwrap();
        assert!(!saved.id.is_empty());
        assert_eq!(saved.title, "Alex Sample");
        assert!(store.exists(&saved.id));
        assert_eq!(store.load(&saved.id).unwrap(), saved);

        let mut doc = ResumeDocument::new("");
        doc.id.clear();
        doc.title.clear();
        let saved = store.save(doc).unwrap();
        assert_eq!(saved.title, "Untitled resume");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn overwrite_keeps_history_snapshots() {
        let root = temp_root("history");
        let store = Store::open(root.clone()).unwrap();

        let mut doc = store.save(sample("Alex Sample")).unwrap();
        assert!(!store.history_dir(&doc.id).exists());

        doc.summary = "First edit.".into();
        let mut doc = store.save(doc).unwrap();
        doc.summary = "Second edit.".into();
        let doc = store.save(doc).unwrap();
        assert_eq!(store.load(&doc.id).unwrap().summary, "Second edit.");

        let history = store.history_dir(&doc.id);
        let mut files: Vec<PathBuf> = fs::read_dir(&history)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        assert_eq!(files.len(), 2);
        let first = fs::read_to_string(&files[0]).unwrap();
        let second = fs::read_to_string(&files[1]).unwrap();
        assert!(first.contains("Sample summary."));
        assert!(second.contains("First edit."));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn history_is_pruned_to_the_limit() {
        let root = temp_root("prune");
        let store = Store::open(root.clone()).unwrap();
        let mut doc = store.save(sample("Alex Sample")).unwrap();
        for i in 0..(HISTORY_LIMIT + 5) {
            doc.summary = format!("Edit number {i}.");
            doc = store.save(doc).unwrap();
        }
        let count = fs::read_dir(store.history_dir(&doc.id)).unwrap().count();
        assert_eq!(count, HISTORY_LIMIT);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn list_returns_sorted_summaries() {
        let root = temp_root("list");
        let store = Store::open(root.clone()).unwrap();

        let mut a = sample("Alex Sample");
        a.id = "first".into();
        a.title = "First resume".into();
        store.save(a).unwrap();
        let mut b = sample("Blake Example");
        b.id = "second".into();
        b.title = "Second resume".into();
        store.save(b).unwrap();
        // A broken file must not break the list.
        fs::write(root.join("resumes").join("broken.json"), "{not json").unwrap();

        let items = store.list().unwrap();
        assert_eq!(items.len(), 2);
        let first = items.iter().find(|i| i.id == "first").unwrap();
        assert_eq!(first.title, "First resume");
        assert_eq!(first.name, "Alex Sample");
        assert!(items.iter().any(|i| i.id == "second" && i.name == "Blake Example"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_files_are_migrated_on_load() {
        let root = temp_root("migrate");
        let store = Store::open(root.clone()).unwrap();
        let legacy = r#"{"basics":{"name":"Alex Sample"},"summary":"Old file."}"#;
        fs::write(root.join("resumes").join("legacy.json"), legacy).unwrap();

        let loaded = store.load("legacy").unwrap();
        assert_eq!(loaded.id, "legacy");
        assert_eq!(loaded.format_version, FORMAT_VERSION);
        assert_eq!(loaded.title, "Alex Sample");
        assert_eq!(loaded.summary, "Old file.");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn load_of_future_format_is_refused() {
        let root = temp_root("future");
        let store = Store::open(root.clone()).unwrap();
        let future = format!(
            r#"{{"format_version":{},"basics":{{"name":"Alex Sample"}}}}"#,
            FORMAT_VERSION + 1
        );
        fs::write(root.join("resumes").join("future.json"), future).unwrap();
        let err = store.load("future").unwrap_err();
        assert!(err.contains("Update ResumeHydra"), "got: {err}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_removes_resume_and_history() {
        let root = temp_root("delete");
        let store = Store::open(root.clone()).unwrap();

        let mut doc = sample("Alex Sample");
        doc.experience = vec![ExperienceEntry::new()];
        let doc = store.save(doc).unwrap();
        let mut doc = doc;
        doc.summary = "Edit.".into();
        let doc = store.save(doc).unwrap();
        assert!(store.history_dir(&doc.id).exists());

        store.delete(&doc.id).unwrap();
        assert!(!store.exists(&doc.id));
        assert!(!store.history_dir(&doc.id).exists());
        assert!(store.delete(&doc.id).is_err());
        assert!(store.load(&doc.id).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn bad_ids_are_refused_without_touching_disk() {
        let root = temp_root("badids");
        let store = Store::open(root.clone()).unwrap();
        let mut doc = sample("Alex Sample");
        doc.id = "../escape".into();
        assert!(store.save(doc).is_err());
        assert!(!root.parent().unwrap().join("escape.json").exists());
        assert!(store.load("../escape").is_err());
        assert!(!store.exists("../escape"));
        let _ = fs::remove_dir_all(&root);
    }
}
