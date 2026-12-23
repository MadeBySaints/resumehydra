//! The resume data model. This is the shape stored in `.resumehydra.json`
//! files and sent between the local server and the local web UI.

use serde::{Deserialize, Serialize};

use crate::{new_id, now_rfc3339};

/// Current version of the resume *document format* (not the app version).
/// Bump this and add a step in `crate::version` when the shape changes.
pub const FORMAT_VERSION: u32 = 1;

fn default_format_version() -> u32 {
    FORMAT_VERSION
}

/// A whole resume document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResumeDocument {
    /// Version of this document's format. Used to migrate older files.
    #[serde(default = "default_format_version")]
    pub format_version: u32,
    /// Stable id, also the file name in the local data folder.
    #[serde(default)]
    pub id: String,
    /// Internal name shown in the resume list (not printed on the resume).
    #[serde(default)]
    pub title: String,
    /// Last time the document was saved, RFC 3339 UTC.
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub basics: Basics,
    /// Section headings. Defaults are English; a document can rename them.
    #[serde(default)]
    pub headings: Headings,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub skills: Vec<SkillGroup>,
    #[serde(default)]
    pub experience: Vec<ExperienceEntry>,
    #[serde(default)]
    pub earlier_work: Vec<EarlierRole>,
    #[serde(default)]
    pub projects: Vec<ProjectEntry>,
    #[serde(default)]
    pub education: Vec<EducationEntry>,
    #[serde(default)]
    pub certifications: Vec<Certification>,
    #[serde(default)]
    pub custom_sections: Vec<CustomSection>,
}

impl Default for ResumeDocument {
    fn default() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            id: String::new(),
            title: String::new(),
            updated_at: String::new(),
            basics: Basics::default(),
            headings: Headings::default(),
            summary: String::new(),
            skills: Vec::new(),
            experience: Vec::new(),
            earlier_work: Vec::new(),
            projects: Vec::new(),
            education: Vec::new(),
            certifications: Vec::new(),
            custom_sections: Vec::new(),
        }
    }
}

impl ResumeDocument {
    /// A new, empty document with a fresh id and the current format version.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            title: title.into(),
            updated_at: now_rfc3339(),
            ..Self::default()
        }
    }
}

/// Contact details and name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Basics {
    pub name: String,
    /// Headline under the name, for example "Software Engineer".
    pub headline: String,
    pub email: String,
    pub phone: String,
    /// Free text, for example "Sampletown, PA 18000".
    pub location: String,
    /// Personal site, for example "example.dev".
    pub website: String,
    pub profiles: Vec<Profile>,
}

/// A link to a profile, for example GitHub or LinkedIn.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    /// Site name, for example "GitHub".
    pub network: String,
    pub username: String,
    pub url: String,
}

/// Titles of the sections on a resume. Change one to say "Technical Skills"
/// instead of "Skills", for example.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Headings {
    pub summary: String,
    pub skills: String,
    pub experience: String,
    pub earlier_work: String,
    pub projects: String,
    pub education: String,
    pub certifications: String,
}

impl Default for Headings {
    fn default() -> Self {
        Self {
            summary: "Summary".into(),
            skills: "Skills".into(),
            experience: "Experience".into(),
            earlier_work: "Earlier Work".into(),
            projects: "Projects".into(),
            education: "Education".into(),
            certifications: "Certifications".into(),
        }
    }
}

/// One skill group, for example name "Languages" with keywords
/// ["TypeScript", "Rust", ...].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SkillGroup {
    pub name: String,
    pub keywords: Vec<String>,
}

/// One job, contract or independent-work entry.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExperienceEntry {
    pub id: String,
    /// Employer or organization name.
    pub company: String,
    /// Job title, for example "Independent Software Developer".
    pub role: String,
    pub location: String,
    /// Free text, for example "2017", "February 2019", or a placeholder.
    pub start: String,
    /// Free text, for example "present" or "May 2022".
    pub end: String,
    /// True when the end date is "present".
    pub is_current: bool,
    /// Optional short description before the bullets.
    pub summary: String,
    pub bullets: Vec<String>,
}

impl ExperienceEntry {
    /// A new entry with an id. Other fields start empty.
    pub fn new() -> Self {
        Self {
            id: new_id(),
            ..Self::default()
        }
    }
}

/// A short line for the "Earlier Work" section.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EarlierRole {
    pub role: String,
    pub company: String,
    /// Free text, for example "February 2019 to January 2022".
    pub dates: String,
}

/// A project entry. Optional; many resumes put projects under experience.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub highlights: Vec<String>,
    pub tech: Vec<String>,
    pub url: String,
}

impl ProjectEntry {
    pub fn new() -> Self {
        Self {
            id: new_id(),
            ..Self::default()
        }
    }
}

/// A degree or course.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EducationEntry {
    pub id: String,
    pub institution: String,
    /// For example "High school diploma" or "BSc".
    pub degree: String,
    pub location: String,
    pub start: String,
    pub end: String,
    pub details: String,
}

impl EducationEntry {
    pub fn new() -> Self {
        Self {
            id: new_id(),
            ..Self::default()
        }
    }
}

/// A certification or license.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Certification {
    pub name: String,
    pub issuer: String,
    pub date: String,
    pub url: String,
}

/// Any extra section: a title and a list of lines.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomSection {
    pub id: String,
    pub title: String,
    pub items: Vec<String>,
}
