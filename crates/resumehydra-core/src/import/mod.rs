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
        if value.get("format_version").is_some() || value.get("basics").is_some() {
            if value.get("$schema").is_some() && value.get("format_version").is_none() {
                return jsonresume::from_jsonresume(&value);
            }
            return crate::version::parse_document_value(value)
                .map_err(|e| ImportError(e.to_string()));
        }
        return jsonresume::from_jsonresume(&value);
    }
    Err(ImportError(format!(
        "cannot import a file named {filename:?}: expected .json, .docx or .pdf"
    )))
}
