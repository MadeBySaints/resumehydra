//! Import a resume from a file: native backup, JSON Resume, DOCX, or PDF.

use std::fmt;

use crate::model::ResumeDocument;

pub mod docx;
pub mod jsonresume;
pub mod pdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    ResumeHydraJson,
    JsonResume,
    Docx,
    Pdf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError(pub String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ImportError {}

/// Guess the format from the file name and content, then import.
pub fn import_auto(bytes: &[u8], filename: Option<&str>) -> Result<ResumeDocument, ImportError> {
    let lower = filename.unwrap_or("").to_ascii_lowercase();
    if lower.ends_with(".docx") {
        return docx::import(bytes);
    }
    if lower.ends_with(".pdf") {
        return pdf::import(bytes);
    }
    if lower.ends_with(".json") || lower.is_empty() {
        let value: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|e| ImportError(format!("not valid JSON: {e}")))?;
        // A native ResumeHydra document always carries `format_version`.
        if value.get("format_version").is_some() {
            return crate::version::parse_document_value(value)
                .map_err(|e| ImportError(e.to_string()));
        }
        // Without `format_version`, JSON Resume content is detected by its keys
        // so schema-less JSON Resume files do not get parsed as native v0.
        if looks_like_json_resume(&value) {
            return jsonresume::from_jsonresume(&value);
        }
        if value.get("basics").is_some() {
            return crate::version::parse_document_value(value)
                .map_err(|e| ImportError(e.to_string()));
        }
        return jsonresume::from_jsonresume(&value);
    }
    Err(ImportError(format!(
        "cannot import a file named {filename:?}: expected .json, .docx or .pdf"
    )))
}

/// True when a JSON value without `format_version` has JSON Resume markers.
fn looks_like_json_resume(value: &serde_json::Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let has_schema = object.get("$schema").is_some();
    let has_work = object.get("work").is_some();
    let has_label = object
        .get("basics")
        .and_then(serde_json::Value::as_object)
        .map(|basics| basics.get("label").and_then(serde_json::Value::as_str).is_some())
        .unwrap_or(false);
    has_schema || has_work || has_label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_auto_detects_schema_less_json_resume() {
        let json = serde_json::json!({
            "basics": {
                "name": "Alex Rivera",
                "label": "Developer",
                "email": "alex@example.com"
            },
            "work": [
                {
                    "name": "Example Works",
                    "position": "Developer",
                    "startDate": "2021-03"
                }
            ],
            "skills": [
                { "name": "Languages", "keywords": ["Rust", "SQL"] }
            ]
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("resume.json")).unwrap();
        assert_eq!(doc.basics.name, "Alex Rivera");
        assert_eq!(doc.basics.headline, "Developer");
        assert_eq!(doc.basics.email, "alex@example.com");
        assert_eq!(doc.experience.len(), 1);
        assert_eq!(doc.experience[0].company, "Example Works");
        assert_eq!(doc.experience[0].role, "Developer");
        assert_eq!(
            doc.skills[0].keywords,
            vec!["Rust".to_string(), "SQL".to_string()]
        );
    }

    #[test]
    fn import_auto_detects_work_key_without_label() {
        let json = serde_json::json!({
            "basics": { "name": "Sam Example" },
            "work": [{ "name": "Example Co", "position": "Tester", "startDate": "2022" }]
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("resume.json")).unwrap();
        assert_eq!(doc.experience.len(), 1);
        assert_eq!(doc.experience[0].company, "Example Co");
    }

    #[test]
    fn import_auto_detects_json_resume_with_schema() {
        let json = serde_json::json!({
            "$schema": "https://jsonresume.org/schema",
            "basics": {
                "name": "Alex Rivera",
                "label": "Developer"
            },
            "work": [{ "name": "Example Works", "position": "Developer" }]
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("resume.json")).unwrap();
        assert_eq!(doc.basics.headline, "Developer");
        assert_eq!(doc.experience[0].company, "Example Works");
    }

    #[test]
    fn import_auto_detects_label_without_schema_or_work() {
        let json = serde_json::json!({
            "basics": { "name": "Alex Rivera", "label": "Developer" }
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("resume.json")).unwrap();
        assert_eq!(doc.basics.headline, "Developer");
    }

    #[test]
    fn import_auto_keeps_legacy_native_v0_document() {
        let json = serde_json::json!({
            "basics": { "name": "Sam Example", "email": "sam@example.com" },
            "experience": [
                {
                    "company": "Example Co",
                    "role": "Tester",
                    "start": "2022",
                    "end": "present",
                    "is_current": true,
                    "bullets": ["Tested forms."]
                }
            ]
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("backup.json")).unwrap();
        assert_eq!(doc.format_version, crate::model::FORMAT_VERSION);
        assert_eq!(doc.basics.name, "Sam Example");
        assert_eq!(doc.experience.len(), 1);
        assert_eq!(doc.experience[0].company, "Example Co");
        assert_eq!(doc.experience[0].role, "Tester");
        assert_eq!(doc.experience[0].bullets, vec!["Tested forms.".to_string()]);
    }

    #[test]
    fn import_auto_keeps_native_backup_with_format_version() {
        let json = serde_json::json!({
            "format_version": 1,
            "id": "resume-example",
            "title": "Sam Example",
            "basics": { "name": "Sam Example" },
            "experience": [
                { "company": "Example Co", "role": "Tester", "bullets": ["Tested forms."] }
            ]
        });
        let bytes = serde_json::to_vec(&json).unwrap();
        let doc = import_auto(&bytes, Some("backup.json")).unwrap();
        assert_eq!(doc.id, "resume-example");
        assert_eq!(doc.experience.len(), 1);
        assert_eq!(doc.experience[0].company, "Example Co");
        assert_eq!(doc.experience[0].bullets, vec!["Tested forms.".to_string()]);
    }
}
