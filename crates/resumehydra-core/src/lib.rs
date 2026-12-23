//! ResumeHydra core: the resume data model, its versioned file format,
//! deterministic checks, and export/import in several formats.
//!
//! Everything here is local: no network calls, no telemetry.

pub mod checks;
pub mod cover;
pub mod export;
pub mod guard;
pub mod import;
pub mod model;
pub mod version;

pub use model::ResumeDocument;

/// A new random id (UUID v4) for a resume or a section entry.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Current UTC time as an RFC 3339 string, seconds precision, ending in `Z`.
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
