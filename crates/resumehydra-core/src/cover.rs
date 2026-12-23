//! Cover letter data, templates and deterministic fill-in-the-blanks text.
//!
//! A cover letter is stored next to the resumes in the local data folder. The
//! builder uses plain fields so the web UI can show one simple form. The same
//! fields feed the built-in templates, the optional AI rewrite and the export.

use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};

use crate::model::ResumeDocument;

/// Current version of the cover letter document format.
pub const COVER_FORMAT_VERSION: u32 = 1;

fn cover_format_version() -> u32 {
    COVER_FORMAT_VERSION
}

/// One built-in cover letter template shown in the builder.
#[derive(Debug, Clone, Serialize)]
pub struct TemplateInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

static TEMPLATES: &[TemplateInfo] = &[
    TemplateInfo {
        id: "classic",
        name: "Classic professional",
        description: "Clear and formal. A safe choice for most jobs.",
    },
    TemplateInfo {
        id: "warm",
        name: "Warm and personal",
        description: "Friendly and direct, with your reason for applying up front.",
    },
    TemplateInfo {
        id: "direct",
        name: "Short and direct",
        description: "Three short paragraphs. Good when you want to keep it brief.",
    },
];

/// The built-in cover letter templates.
pub fn templates() -> &'static [TemplateInfo] {
    TEMPLATES
}

/// One cover letter document. Every text field is a blank the user can fill.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoverLetter {
    /// Version of this document's format.
    #[serde(default = "cover_format_version")]
    pub format_version: u32,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub template: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub website: String,
    /// Date printed above the letter, for example "December 23, 2026".
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub recipient_name: String,
    #[serde(default)]
    pub recipient_title: String,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub company_location: String,
    #[serde(default)]
    pub job_title: String,
    #[serde(default)]
    pub job_source: String,
    #[serde(default)]
    pub why_company: String,
    #[serde(default)]
    pub relevant_experience: String,
    #[serde(default)]
    pub top_achievement: String,
    #[serde(default)]
    pub closing_note: String,
    /// Letter body from greeting through sign-off. Empty means "use the
    /// template builder".
    #[serde(default)]
    pub body: String,
}

impl Default for CoverLetter {
    fn default() -> Self {
        Self {
            format_version: COVER_FORMAT_VERSION,
            id: String::new(),
            title: String::new(),
            template: String::new(),
            updated_at: String::new(),
            full_name: String::new(),
            email: String::new(),
            phone: String::new(),
            location: String::new(),
            website: String::new(),
            date: String::new(),
            recipient_name: String::new(),
            recipient_title: String::new(),
            company_name: String::new(),
            company_location: String::new(),
            job_title: String::new(),
            job_source: String::new(),
            why_company: String::new(),
            relevant_experience: String::new(),
            top_achievement: String::new(),
            closing_note: String::new(),
            body: String::new(),
        }
    }
}

/// A new, empty cover letter with today's date and the classic template.
pub fn new_cover_letter() -> CoverLetter {
    let today = Local::now();
    let date = format!("{} {}, {}", today.format("%B"), today.day(), today.year());
    CoverLetter {
        format_version: COVER_FORMAT_VERSION,
        template: "classic".into(),
        date,
        ..CoverLetter::default()
    }
}

/// Force valid format and template values.
pub fn normalize(doc: &mut CoverLetter) {
    doc.format_version = COVER_FORMAT_VERSION;
    let template = doc.template.trim().to_ascii_lowercase();
    doc.template = if template_info(&template).is_some() {
        template
    } else {
        "classic".into()
    };
}

/// Look up one built-in template by id.
pub fn template_info(id: &str) -> Option<&'static TemplateInfo> {
    let id = id.trim();
    TEMPLATES.iter().find(|item| item.id == id)
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trim_end_punct(value: &str) -> &str {
    value.trim().trim_end_matches(['.', '!', '?', ':', ';', ','])
}

fn ensure_period(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    let last = value.chars().last().unwrap_or('.');
    if matches!(last, '.' | '!' | '?') {
        value.to_string()
    } else {
        format!("{value}.")
    }
}

fn as_sentence(value: &str) -> String {
    let value = one_line(value);
    if value.is_empty() {
        return String::new();
    }
    let mut chars = value.chars();
    let first = chars.next().unwrap_or(' ').to_uppercase().to_string();
    let rest: String = chars.collect();
    ensure_period(&format!("{first}{rest}"))
}

fn looks_like_sentence(value: &str) -> bool {
    let value = value.trim();
    ["I ", "I'", "My ", "We ", "Our "]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

/// Turn a short answer into a sentence. Full sentences stay as written;
/// phrases are joined to the prefix.
fn phrase_sentence(prefix: &str, value: &str) -> String {
    let text = one_line(value);
    if text.is_empty() {
        return String::new();
    }
    if looks_like_sentence(&text) {
        ensure_period(&text)
    } else {
        ensure_period(&format!("{prefix}{}", trim_end_punct(&text)))
    }
}

fn strip_because(value: &str) -> String {
    let trimmed = value.trim();
    match trimmed.get(..8) {
        Some(prefix) if prefix.eq_ignore_ascii_case("because ") => {
            trimmed.get(8..).unwrap_or("").trim().to_string()
        }
        _ => trimmed.to_string(),
    }
}

fn greeting(doc: &CoverLetter) -> String {
    let name = one_line(&doc.recipient_name);
    let name = if name.is_empty() {
        "Hiring Manager".to_string()
    } else {
        name
    };
    format!("Dear {name},")
}

fn role_phrase(doc: &CoverLetter) -> String {
    let role = one_line(&doc.job_title);
    if role.is_empty() {
        "the open position".into()
    } else if role.to_ascii_lowercase().starts_with("the ") {
        role
    } else {
        format!("the {role} position")
    }
}

fn company(doc: &CoverLetter) -> String {
    let name = one_line(&doc.company_name);
    if name.is_empty() {
        "your company".into()
    } else {
        name
    }
}

fn source_sentence(doc: &CoverLetter) -> String {
    let source = one_line(&doc.job_source);
    if source.is_empty() {
        String::new()
    } else {
        format!(
            "I learned about this opening through {}.",
            trim_end_punct(&source)
        )
    }
}

fn experience_sentence(doc: &CoverLetter, prefix: &str) -> String {
    let text = one_line(&doc.relevant_experience);
    if text.is_empty() {
        return String::new();
    }
    phrase_sentence(prefix, &text)
}

fn achievement_sentence(doc: &CoverLetter, lead: &str) -> String {
    let text = one_line(&doc.top_achievement);
    if text.is_empty() {
        String::new()
    } else {
        format!("{lead}{}", as_sentence(&text))
    }
}

fn reason_sentence(doc: &CoverLetter) -> String {
    let why = one_line(&doc.why_company);
    if why.is_empty() {
        return String::new();
    }
    let why = strip_because(&why);
    if looks_like_sentence(&why) {
        ensure_period(&why)
    } else {
        format!(
            "I am drawn to {} because {}.",
            company(doc),
            trim_end_punct(&why)
        )
    }
}

fn closing_sentence(doc: &CoverLetter) -> String {
    let text = one_line(&doc.closing_note);
    as_sentence(&text)
}

fn signoff(doc: &CoverLetter) -> String {
    let name = one_line(&doc.full_name);
    if name.is_empty() {
        "Sincerely,".into()
    } else {
        format!("Sincerely,\n{name}")
    }
}

fn closing_paragraph(closing: &str) -> String {
    if closing.is_empty() {
        "Thank you for your time and consideration. I would welcome the chance to talk about how I can help your team.".into()
    } else if closing.to_ascii_lowercase().contains("thank") {
        closing.to_string()
    } else {
        format!("{closing} Thank you for your time and consideration.")
    }
}

fn join_paragraphs(paragraphs: &[String]) -> String {
    paragraphs
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Build the letter body (greeting through sign-off) from the filled blanks.
/// The contact header, date and recipient block are added by the preview and
/// the exporters. If `doc.body` already has text, callers can show that
/// instead.
pub fn build_letter(doc: &CoverLetter) -> String {
    let mut normalized = doc.clone();
    normalize(&mut normalized);
    let template = normalized.template.as_str();
    let greeting = greeting(&normalized);
    let signoff = signoff(&normalized);
    let role = role_phrase(&normalized);
    let company = company(&normalized);
    let source = source_sentence(&normalized);
    let mut paragraphs: Vec<String> = vec![greeting];

    match template {
        "warm" => {
            let mut opening = format!("I was glad to see {role} at {company}.");
            if !source.is_empty() {
                opening.push(' ');
                opening.push_str(&source);
            }
            if let Some(why) = {
                let why = one_line(&normalized.why_company);
                if why.is_empty() {
                    None
                } else {
                    let why = strip_because(&why);
                    Some(if looks_like_sentence(&why) {
                        ensure_period(&why)
                    } else {
                        format!(
                            "What draws me to {company} is that {}.",
                            trim_end_punct(&why)
                        )
                    })
                }
            } {
                opening.push(' ');
                opening.push_str(&why);
            } else {
                opening.push_str(" The work your team does is the kind of work I want to support.");
            }
            paragraphs.push(opening);

            let mut middle = String::new();
            let experience = experience_sentence(
                &normalized,
                "In my recent work, I have focused on ",
            );
            if experience.is_empty() {
                middle.push_str("I bring a practical, steady approach to the work and a strong wish to help your team succeed.");
            } else {
                middle.push_str(&experience);
            }
            let achievement = achievement_sentence(&normalized, "A result I am proud of: ");
            if !achievement.is_empty() {
                middle.push(' ');
                middle.push_str(&achievement);
            }
            paragraphs.push(middle);

            paragraphs.push(closing_paragraph(&closing_sentence(&normalized)));
        }
        "direct" => {
            let mut opening = format!("I am applying for {role} at {company}.");
            if !source.is_empty() {
                opening.push(' ');
                opening.push_str(&source);
            }
            paragraphs.push(opening);

            let mut middle = experience_sentence(&normalized, "I have direct experience in ");
            if middle.is_empty() {
                middle.push_str("I have the skills and work habits this role needs.");
            }
            let achievement = achievement_sentence(&normalized, "Key result: ");
            if !achievement.is_empty() {
                middle.push(' ');
                middle.push_str(&achievement);
            }
            paragraphs.push(middle);

            let mut last = String::new();
            let why = one_line(&normalized.why_company);
            if why.is_empty() {
                last.push_str(&format!(
                    "I am interested in {company} and would welcome the chance to talk."
                ));
            } else {
                let why = strip_because(&why);
                if looks_like_sentence(&why) {
                    last.push_str(&ensure_period(&why));
                    last.push_str(&format!(
                        " I would welcome the chance to talk about {company}."
                    ));
                } else {
                    last.push_str(&format!(
                        "I want to work at {company} because {}.",
                        trim_end_punct(&why)
                    ));
                    last.push_str(" I would welcome the chance to talk.");
                }
            }
            let closing = closing_sentence(&normalized);
            if !closing.is_empty() {
                last.push(' ');
                last.push_str(&closing);
            }
            paragraphs.push(last);
        }
        _ => {
            let mut opening = format!("I am writing to apply for {role} at {company}.");
            if !source.is_empty() {
                opening.push(' ');
                opening.push_str(&source);
            }
            paragraphs.push(opening);

            let mut middle = String::new();
            let experience = experience_sentence(&normalized, "My background includes ");
            if experience.is_empty() {
                middle.push_str("I have the skills, care and follow-through this role needs.");
            } else {
                middle.push_str(&experience);
            }
            let achievement = achievement_sentence(&normalized, "A result I am proud of: ");
            if !achievement.is_empty() {
                middle.push(' ');
                middle.push_str(&achievement);
            }
            paragraphs.push(middle);

            let reason = reason_sentence(&normalized);
            paragraphs.push(if reason.is_empty() {
                format!(
                    "I am interested in {company} and the work your team does. I would bring care, steady follow-through and a wish to learn."
                )
            } else {
                reason
            });

            paragraphs.push(closing_paragraph(&closing_sentence(&normalized)));
        }
    }

    [join_paragraphs(&paragraphs), signoff].join("\n\n")
}

/// Fill contact fields and simple experience answers from a resume. Only data
/// already in the resume is used. Existing text is kept when the resume has
/// nothing for that field.
pub fn apply_resume(doc: &mut CoverLetter, resume: &ResumeDocument) {
    let basics = &resume.basics;
    if !basics.name.trim().is_empty() {
        doc.full_name = basics.name.trim().to_string();
    }
    if !basics.email.trim().is_empty() {
        doc.email = basics.email.trim().to_string();
    }
    if !basics.phone.trim().is_empty() {
        doc.phone = basics.phone.trim().to_string();
    }
    if !basics.location.trim().is_empty() {
        doc.location = basics.location.trim().to_string();
    }
    if !basics.website.trim().is_empty() {
        doc.website = basics.website.trim().to_string();
    }

    if doc.relevant_experience.trim().is_empty() {
        let mut parts: Vec<String> = Vec::new();
        let headline = one_line(&basics.headline);
        if !headline.is_empty() {
            parts.push(headline);
        }
        if let Some(entry) = resume.experience.iter().find(|entry| {
            !entry.role.trim().is_empty() || !entry.company.trim().is_empty()
        }) {
            let role = one_line(&entry.role);
            let company = one_line(&entry.company);
            match (role.is_empty(), company.is_empty()) {
                (false, false) => parts.push(format!("{role} at {company}")),
                (false, true) => parts.push(role),
                (true, false) => parts.push(company),
                (true, true) => {}
            }
        }
        let mut keywords: Vec<String> = Vec::new();
        for group in &resume.skills {
            for keyword in &group.keywords {
                let keyword = one_line(keyword);
                if !keyword.is_empty()
                    && !keywords.iter().any(|existing| existing == &keyword)
                {
                    keywords.push(keyword);
                }
                if keywords.len() >= 4 {
                    break;
                }
            }
            if keywords.len() >= 4 {
                break;
            }
        }
        if !keywords.is_empty() {
            parts.push(format!("skills in {}", keywords.join(", ")));
        }
        if parts.is_empty() {
            let summary = one_line(&resume.summary);
            if !summary.is_empty() {
                parts.push(trim_end_punct(&summary).to_string());
            }
        }
        if !parts.is_empty() {
            doc.relevant_experience = parts.join("; ");
        }
    }

    if doc.top_achievement.trim().is_empty() {
        'outer: for entry in &resume.experience {
            for bullet in &entry.bullets {
                let bullet = one_line(bullet);
                if !bullet.is_empty() {
                    doc.top_achievement = bullet;
                    break 'outer;
                }
            }
        }
    }
}

fn ascii_words(value: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch);
        } else {
            pending_dash = true;
        }
    }
    out
}

/// An ASCII-safe file name stem for exports, for example
/// `Alex-Sample-Cover-Letter-Acme`.
pub fn export_file_stem(doc: &CoverLetter) -> String {
    let person = ascii_words(&doc.full_name);
    let company = ascii_words(&doc.company_name);
    let mut parts: Vec<&str> = Vec::new();
    if !person.is_empty() {
        parts.push(&person);
    }
    if !person.is_empty() || !company.is_empty() {
        parts.push("Cover-Letter");
    }
    if !company.is_empty() {
        parts.push(&company);
    }
    let joined = parts.join("-");
    let trimmed = joined.trim_matches('-');
    if trimmed.is_empty() {
        return "cover-letter".into();
    }
    let mut stem: String = trimmed.chars().take(80).collect();
    while stem.ends_with('-') {
        stem.pop();
    }
    if stem.is_empty() {
        "cover-letter".into()
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Basics, ExperienceEntry, SkillGroup};

    fn sample_cover() -> CoverLetter {
        let mut doc = new_cover_letter();
        doc.full_name = "Alex Sample".into();
        doc.recipient_name = "Jordan Lee".into();
        doc.company_name = "Acme Widgets".into();
        doc.job_title = "Operations Coordinator".into();
        doc.job_source = "the company careers page".into();
        doc.why_company = "your team solves practical problems for local shops".into();
        doc.relevant_experience = "scheduling, dispatch and customer support".into();
        doc.top_achievement = "cut scheduling errors by 15 percent".into();
        doc.closing_note = "I am available to start in two weeks".into();
        doc
    }

    #[test]
    fn templates_are_present() {
        let list = templates();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].id, "classic");
        assert_eq!(list[1].id, "warm");
        assert_eq!(list[2].id, "direct");
        assert!(list.iter().all(|t| !t.name.is_empty() && !t.description.is_empty()));
        assert!(template_info("warm").is_some());
        assert!(template_info("nope").is_none());
    }

    #[test]
    fn defaults_and_partial_json_load() {
        let fresh = new_cover_letter();
        assert_eq!(fresh.format_version, COVER_FORMAT_VERSION);
        assert_eq!(fresh.template, "classic");
        assert!(!fresh.date.is_empty());
        assert!(fresh.body.is_empty());

        let partial: CoverLetter = serde_json::from_str(r#"{"full_name":"Alex Sample"}"#).unwrap();
        assert_eq!(partial.format_version, COVER_FORMAT_VERSION);
        assert_eq!(partial.full_name, "Alex Sample");
        assert_eq!(partial.template, "");

        let mut doc = partial;
        normalize(&mut doc);
        assert_eq!(doc.template, "classic");
        doc.template = "Warm".into();
        normalize(&mut doc);
        assert_eq!(doc.template, "warm");
        doc.template = "invented".into();
        normalize(&mut doc);
        assert_eq!(doc.template, "classic");
    }

    #[test]
    fn build_letter_for_all_templates() {
        let mut doc = sample_cover();
        for template in ["classic", "warm", "direct"] {
            doc.template = template.into();
            let letter = build_letter(&doc);
            assert!(letter.starts_with("Dear Jordan Lee,"), "{template}: {letter}");
            assert!(letter.contains("Sincerely,\nAlex Sample"), "{template}: {letter}");
            assert!(letter.contains("Acme Widgets"), "{template}: {letter}");
            assert!(letter.contains("Operations Coordinator"), "{template}: {letter}");
            assert!(letter.contains("Cut scheduling errors by 15 percent"), "{template}: {letter}");
            assert!(!letter.contains('{') && !letter.contains('}'), "{template}: {letter}");
        }
        let classic = {
            doc.template = "classic".into();
            build_letter(&doc)
        };
        doc.template = "direct".into();
        let direct = build_letter(&doc);
        assert_ne!(classic, direct);
    }

    #[test]
    fn build_letter_handles_empty_blanks() {
        let mut doc = CoverLetter::default();
        normalize(&mut doc);
        for template in ["classic", "warm", "direct"] {
            doc.template = template.into();
            let letter = build_letter(&doc);
            assert!(letter.starts_with("Dear Hiring Manager,"), "{template}: {letter}");
            assert!(letter.contains("Sincerely,"), "{template}: {letter}");
            assert!(letter.contains("your company"), "{template}: {letter}");
            assert!(letter.contains("the open position"), "{template}: {letter}");
            assert!(!letter.contains('{') && !letter.contains('}'), "{template}: {letter}");
            assert!(!letter.contains("  "), "{template}: {letter}");
            assert!(letter.lines().count() >= 5, "{template}: {letter}");
        }

        doc.template = "warm".into();
        doc.why_company = "because your team helps people".into();
        let warm = build_letter(&doc);
        assert!(warm.contains("your team helps people"), "{warm}");
        assert!(!warm.contains("because because"), "{warm}");

        doc.why_company = "I admire the company's clear focus.".into();
        let warm2 = build_letter(&doc);
        assert!(warm2.contains("I admire the company's clear focus."), "{warm2}");
    }

    #[test]
    fn apply_resume_fills_only_from_resume_data() {
        let mut doc = new_cover_letter();
        doc.full_name = "Old Name".into();
        doc.why_company = "keep this".into();
        doc.closing_note = "keep closing".into();
        doc.body = "keep body".into();

        let mut resume = ResumeDocument::new("Sample");
        resume.basics = Basics {
            name: "Alex Sample".into(),
            headline: "Operations lead".into(),
            email: "alex@example.com".into(),
            phone: "".into(),
            location: "Sampletown, PA".into(),
            website: "example.dev".into(),
            profiles: vec![],
        };
        resume.skills = vec![
            SkillGroup {
                name: "Operations".into(),
                keywords: vec!["Scheduling".into(), "Dispatch".into(), "Scheduling".into()],
            },
            SkillGroup {
                name: "Tools".into(),
                keywords: vec!["Excel".into(), "SQL".into(), "Extra".into()],
            },
        ];
        resume.experience = vec![
            ExperienceEntry {
                id: "one".into(),
                company: "Acme Widgets".into(),
                role: "Operations Coordinator".into(),
                bullets: vec!["".into(), "Cut scheduling errors by 15 percent.".into()],
                ..ExperienceEntry::default()
            },
            ExperienceEntry {
                id: "two".into(),
                company: "Older Co".into(),
                role: "Clerk".into(),
                bullets: vec!["Second bullet.".into()],
                ..ExperienceEntry::default()
            },
        ];
        resume.summary = "Unused because other data exists.".into();

        apply_resume(&mut doc, &resume);
        assert_eq!(doc.full_name, "Alex Sample");
        assert_eq!(doc.email, "alex@example.com");
        assert_eq!(doc.phone, "");
        assert_eq!(doc.location, "Sampletown, PA");
        assert_eq!(doc.website, "example.dev");
        assert!(doc.relevant_experience.contains("Operations lead"));
        assert!(doc.relevant_experience.contains("Operations Coordinator at Acme Widgets"));
        assert!(doc.relevant_experience.contains("Scheduling"));
        assert!(doc.relevant_experience.contains("SQL"));
        assert!(!doc.relevant_experience.contains("Extra"));
        assert_eq!(doc.top_achievement, "Cut scheduling errors by 15 percent.");
        assert_eq!(doc.why_company, "keep this");
        assert_eq!(doc.closing_note, "keep closing");
        assert_eq!(doc.body, "keep body");

        // Existing answers are not overwritten.
        doc.relevant_experience = "My own words.".into();
        doc.top_achievement = "My own result.".into();
        apply_resume(&mut doc, &resume);
        assert_eq!(doc.relevant_experience, "My own words.");
        assert_eq!(doc.top_achievement, "My own result.");
    }

    #[test]
    fn apply_resume_uses_summary_when_no_other_data() {
        let mut doc = new_cover_letter();
        let mut resume = ResumeDocument::new("Sample");
        resume.summary = "I build clear reports and fix messy data.".into();
        apply_resume(&mut doc, &resume);
        assert_eq!(doc.relevant_experience, "I build clear reports and fix messy data");
        assert!(doc.top_achievement.is_empty());
        assert!(doc.full_name.is_empty());
    }

    #[test]
    fn export_file_stem_is_safe_ascii() {
        let mut doc = new_cover_letter();
        assert_eq!(export_file_stem(&doc), "cover-letter");

        doc.full_name = "Alex Sample".into();
        doc.company_name = "Acme".into();
        assert_eq!(
            export_file_stem(&doc),
            "Alex-Sample-Cover-Letter-Acme"
        );

        doc.full_name = "José / Q. Sample".into();
        doc.company_name = "***".into();
        let stem = export_file_stem(&doc);
        assert_eq!(stem, "Jos-Q-Sample-Cover-Letter");
        assert!(stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));

        doc.full_name = "A".repeat(200);
        doc.company_name = "B".repeat(200);
        let long = export_file_stem(&doc);
        assert!(long.len() <= 80);
        assert!(!long.ends_with('-'));
        assert!(long.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }
}
