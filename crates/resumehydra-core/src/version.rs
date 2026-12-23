//! Document format versioning and migrations.
//!
//! Every saved resume carries `format_version`. When the shape of the model
//! changes, `FORMAT_VERSION` goes up and a new step is added to
//! `MIGRATIONS`. Older files are migrated forward on load. Files from a newer
//! version than this app knows are refused with a clear message, never
//! truncated or overwritten.

use std::fmt;

use serde_json::{Map, Value};

use crate::model::{ResumeDocument, FORMAT_VERSION};

/// Errors from reading or migrating a resume file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionError {
    /// The file is valid JSON but not a JSON object.
    NotAnObject,
    /// The version field is not a non-negative whole number.
    BadVersion(String),
    /// The file was written by a newer app with a newer format.
    FutureFormat { found: u32, supported: u32 },
    /// A migration step failed.
    Migration { from: u32, message: String },
    /// The document does not match the model.
    Invalid(String),
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionError::NotAnObject => write!(f, "the file does not contain a JSON object"),
            VersionError::BadVersion(v) => {
                write!(f, "the format version is not a whole number: {v}")
            }
            VersionError::FutureFormat { found, supported } => write!(
                f,
                "this file uses format version {found}, but this version of ResumeHydra supports up to {supported}. Update ResumeHydra to open it."
            ),
            VersionError::Migration { from, message } => {
                write!(f, "could not update a version {from} file: {message}")
            }
            VersionError::Invalid(message) => write!(f, "invalid resume file: {message}"),
        }
    }
}

impl std::error::Error for VersionError {}

/// One forward migration step: takes a document at `from` and returns the
/// document at `from + 1`.
type MigrationFn = fn(&mut Map<String, Value>) -> Result<(), String>;

struct Migration {
    from: u32,
    to: u32,
    run: MigrationFn,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        from: 0,
        to: 1,
        run: migrate_0_to_1,
    },
    // Add new steps here, for example:
    // Migration { from: 1, to: 2, run: migrate_1_to_2 },
];

/// Read the format version from a raw JSON value. A document with no
/// version field is treated as version 0 (the original, unversioned shape).
pub fn detect_format_version(value: &Value) -> Result<u32, VersionError> {
    let object = value.as_object().ok_or(VersionError::NotAnObject)?;
    match object.get("format_version") {
        None => Ok(0),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| VersionError::BadVersion(n.to_string())),
        Some(other) => Err(VersionError::BadVersion(other.to_string())),
    }
}

/// Version 0 -> 1: the first versioned shape. It adds `format_version`, an
/// id, a title and the section headings. Everything else already matched
/// the model (with defaults for missing fields).
fn migrate_0_to_1(object: &mut Map<String, Value>) -> Result<(), String> {
    object.insert("format_version".into(), Value::from(1));
    let has_id = object
        .get("id")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_id {
        object.insert("id".into(), Value::from(crate::new_id()));
    }
    let has_title = object
        .get("title")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_title {
        let name = object
            .get("basics")
            .and_then(Value::as_object)
            .and_then(|b| b.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let title = if name.is_empty() {
            "Untitled resume".to_string()
        } else {
            name
        };
        object.insert("title".into(), Value::from(title));
    }
    if !object.contains_key("headings") {
        object.insert("headings".into(), Value::from(serde_json::json!({})));
    }
    Ok(())
}

/// Bring a raw JSON value up to the current format version.
pub fn migrate_value(mut value: Value) -> Result<Value, VersionError> {
    let mut version = detect_format_version(&value)?;
    if version > FORMAT_VERSION {
        return Err(VersionError::FutureFormat {
            found: version,
            supported: FORMAT_VERSION,
        });
    }
    while version < FORMAT_VERSION {
        let step = MIGRATIONS
            .iter()
            .find(|m| m.from == version)
            .ok_or(VersionError::Migration {
                from: version,
                message: format!("no migration step from version {version}"),
            })?;
        let object = value.as_object_mut().ok_or(VersionError::NotAnObject)?;
        (step.run)(object).map_err(|message| VersionError::Migration {
            from: version,
            message,
        })?;
        let after = detect_format_version(&value)?;
        if after != step.to {
            return Err(VersionError::Migration {
                from: version,
                message: format!(
                    "step claimed to reach version {} but the file says {after}",
                    step.to
                ),
            });
        }
        version = step.to;
    }
    Ok(value)
}

/// Validate a raw JSON value and return the typed document.
pub fn parse_document_value(value: Value) -> Result<ResumeDocument, VersionError> {
    let migrated = migrate_value(value)?;
    let doc: ResumeDocument = serde_json::from_value(migrated)
        .map_err(|e| VersionError::Invalid(e.to_string()))?;
    Ok(doc)
}

/// Parse JSON text into a document, migrating older formats.
pub fn parse_document_str(text: &str) -> Result<ResumeDocument, VersionError> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| VersionError::Invalid(e.to_string()))?;
    parse_document_value(value)
}

/// Serialize a document to its JSON value. The version field is always set
/// to the current format version.
pub fn to_value(doc: &ResumeDocument) -> Value {
    let mut value = serde_json::to_value(doc).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("format_version".into(), Value::from(FORMAT_VERSION));
    }
    value
}

/// Serialize a document to pretty JSON, ready to write to a file.
pub fn to_json_pretty(doc: &ResumeDocument) -> String {
    let mut text = serde_json::to_string_pretty(&to_value(doc)).unwrap_or_default();
    text.push('\n');
    text
}

/// Serialize a document to compact JSON.
pub fn to_json_compact(doc: &ResumeDocument) -> String {
    serde_json::to_string(&to_value(doc)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_document_round_trips() {
        let mut doc = ResumeDocument::new("Test resume");
        doc.basics.name = "Alex Sample".into();
        doc.summary = "Sample summary".into();
        let text = to_json_pretty(&doc);
        let back = parse_document_str(&text).unwrap();
        assert_eq!(doc, back);
        assert_eq!(back.format_version, FORMAT_VERSION);
    }

    #[test]
    fn unversioned_document_migrates_to_current() {
        let legacy = serde_json::json!({
            "basics": { "name": "Alex Sample" },
            "summary": "Old file with no version field."
        });
        let doc = parse_document_value(legacy).unwrap();
        assert_eq!(doc.format_version, FORMAT_VERSION);
        assert_eq!(doc.title, "Alex Sample");
        assert!(!doc.id.is_empty());
        assert_eq!(doc.headings.summary, "Summary");
        assert_eq!(doc.summary, "Old file with no version field.");
    }

    #[test]
    fn future_format_is_refused() {
        let future = serde_json::json!({
            "format_version": FORMAT_VERSION + 1,
            "basics": { "name": "Alex Sample" }
        });
        let err = parse_document_value(future).unwrap_err();
        assert!(matches!(err, VersionError::FutureFormat { .. }));
        assert!(err.to_string().contains("Update ResumeHydra"));
    }

    #[test]
    fn non_object_is_refused() {
        assert_eq!(
            detect_format_version(&Value::Array(vec![])),
            Err(VersionError::NotAnObject)
        );
    }
}
