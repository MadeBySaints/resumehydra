//! Export a resume to other formats.

use std::fmt;

use crate::model::ResumeDocument;

pub mod cover_letter;
pub mod docx;
pub mod html;
pub mod jsonresume;
pub mod markdown;
pub mod pdf;
mod pdf_text;
pub mod text;

/// Export formats offered by the CLI, the local server and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Pdf,
    Docx,
    Markdown,
    Txt,
    Html,
    /// Native backup file (`.resumehydra.json`), lossless.
    ResumeHydraJson,
    JsonResume,
}

impl Format {
    pub const ALL: &'static [Format] = &[
        Format::Pdf,
        Format::Docx,
        Format::Markdown,
        Format::Txt,
        Format::Html,
        Format::ResumeHydraJson,
        Format::JsonResume,
    ];

    /// Parse a format name from the CLI or a query string.
    pub fn parse(value: &str) -> Option<Format> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pdf" => Some(Format::Pdf),
            "docx" | "doc" | "word" => Some(Format::Docx),
            "md" | "markdown" => Some(Format::Markdown),
            "txt" | "text" | "plain" => Some(Format::Txt),
            "html" | "htm" => Some(Format::Html),
            "json" | "resumehydra" | "backup" => Some(Format::ResumeHydraJson),
            "jsonresume" | "json-resume" => Some(Format::JsonResume),
            _ => None,
        }
    }

    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Docx => "docx",
            Format::Markdown => "md",
            Format::Txt => "txt",
            Format::Html => "html",
            Format::ResumeHydraJson => "resumehydra.json",
            Format::JsonResume => "jsonresume.json",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Format::Pdf => "application/pdf",
            Format::Docx => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            Format::Markdown => "text/markdown; charset=utf-8",
            Format::Txt => "text/plain; charset=utf-8",
            Format::Html => "text/html; charset=utf-8",
            Format::ResumeHydraJson | Format::JsonResume => "application/json; charset=utf-8",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(pub String);

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ExportError {}

/// Non-fatal warning from an export.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportWarning {
    /// Characters that have no glyph in any bundled PDF font and show as `?`.
    pub missing_chars: Vec<char>,
}

impl ExportWarning {
    pub fn is_empty(&self) -> bool {
        self.missing_chars.is_empty()
    }

    /// Short ASCII message for the CLI, server header and UI; `None` when clean.
    pub fn message(&self) -> Option<String> {
        let count = self.missing_chars.len();
        if count == 0 {
            return None;
        }
        if count == 1 {
            let ch = self.missing_chars[0];
            return Some(format!(
                "1 character is not in the bundled PDF fonts and shows as ? in the PDF (U+{:04X}).",
                ch as u32
            ));
        }
        let list = self
            .missing_chars
            .iter()
            .take(5)
            .map(|ch| format!("U+{:04X}", *ch as u32))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "{count} characters are not in the bundled PDF fonts and show as ? in the PDF (e.g. {list})."
        ))
    }
}

/// Export a document in the chosen format and return any non-fatal warning.
pub fn export_with_warnings(
    doc: &ResumeDocument,
    format: Format,
) -> Result<(Vec<u8>, ExportWarning), ExportError> {
    match format {
        Format::Pdf => pdf::render_with_warnings(doc),
        Format::Docx => docx::render(doc).map(|bytes| (bytes, ExportWarning::default())),
        Format::Markdown => Ok((markdown::render(doc).into_bytes(), ExportWarning::default())),
        Format::Txt => Ok((text::render(doc).into_bytes(), ExportWarning::default())),
        Format::Html => Ok((html::render(doc).into_bytes(), ExportWarning::default())),
        Format::ResumeHydraJson => Ok((
            crate::version::to_json_pretty(doc).into_bytes(),
            ExportWarning::default(),
        )),
        Format::JsonResume => serde_json::to_vec_pretty(&jsonresume::to_jsonresume(doc))
            .map(|bytes| (bytes, ExportWarning::default()))
            .map_err(|e| ExportError(e.to_string())),
    }
}

/// Export a document in the chosen format.
pub fn export(doc: &ResumeDocument, format: Format) -> Result<Vec<u8>, ExportError> {
    export_with_warnings(doc, format).map(|(bytes, _)| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResumeDocument;

    #[test]
    fn warnings_are_only_reported_for_missing_pdf_glyphs() {
        let mut doc = ResumeDocument::default();
        doc.basics.name = "Alex 😀".into();
        let (_, warning) = export_with_warnings(&doc, Format::Pdf).unwrap();
        assert!(warning.missing_chars.contains(&'😀'));
        let message = warning.message().expect("missing glyphs must produce a message");
        assert!(message.is_ascii(), "message must be ASCII: {message}");
        assert!(message.contains("U+1F600"), "message must name the character: {message}");

        let (_, docx) = export_with_warnings(&doc, Format::Docx).unwrap();
        assert!(docx.is_empty());
        assert!(docx.message().is_none());

        let mut clean = ResumeDocument::default();
        clean.basics.name = "José Дмитрий 李华 한글".into();
        let (_, warning) = export_with_warnings(&clean, Format::Pdf).unwrap();
        assert!(warning.is_empty());
        assert!(warning.message().is_none());
    }
}
