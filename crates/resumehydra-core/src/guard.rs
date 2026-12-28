//! Guard for AI proposals: never let an AI quietly add facts that were not in
//! the resume (numbers, employers, titles, dates, schools, degrees,
//! certifications, projects, contact details), and describe what changed.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::ResumeDocument;

/// One fact that the proposal introduces or changes. The UI asks the user to
/// confirm these before the proposal can be applied.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuardFlag {
    /// number, employer, title, date, education, degree, certification,
    /// project, contact, name, skill, section or headline.
    pub kind: String,
    pub path: String,
    pub message: String,
    pub detail: String,
}

fn norm(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Numeric tokens in text. "1,000" becomes "1000"; "3.5" stays "3.5".
fn numbers_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut token = String::new();
            while i < chars.len() {
                let c = chars[i];
                if c.is_ascii_digit() {
                    token.push(c);
                    i += 1;
                } else if (c == ',' || c == '.')
                    && i + 1 < chars.len()
                    && chars[i + 1].is_ascii_digit()
                {
                    if c == '.' {
                        token.push('.');
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            if !token.is_empty() {
                out.push(token);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Every text field of a resume with its path. Headings and metadata are not
/// facts and are left out.
fn text_fields(doc: &ResumeDocument) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut push = |path: &str, value: &str| {
        if !value.trim().is_empty() {
            fields.push((path.to_string(), value.to_string()));
        }
    };
    push("summary", &doc.summary);
    push("basics.name", &doc.basics.name);
    push("basics.headline", &doc.basics.headline);
    push("basics.email", &doc.basics.email);
    push("basics.phone", &doc.basics.phone);
    push("basics.location", &doc.basics.location);
    push("basics.website", &doc.basics.website);
    for (i, p) in doc.basics.profiles.iter().enumerate() {
        push(&format!("basics.profiles[{i}].network"), &p.network);
        push(&format!("basics.profiles[{i}].username"), &p.username);
        push(&format!("basics.profiles[{i}].url"), &p.url);
    }
    for (i, group) in doc.skills.iter().enumerate() {
        push(&format!("skills[{i}].name"), &group.name);
        for (j, keyword) in group.keywords.iter().enumerate() {
            push(&format!("skills[{i}].keywords[{j}]"), keyword);
        }
    }
    for (i, entry) in doc.experience.iter().enumerate() {
        let base = format!("experience[{i}]");
        push(&format!("{base}.company"), &entry.company);
        push(&format!("{base}.role"), &entry.role);
        push(&format!("{base}.location"), &entry.location);
        push(&format!("{base}.start"), &entry.start);
        push(&format!("{base}.end"), &entry.end);
        push(&format!("{base}.summary"), &entry.summary);
        for (j, bullet) in entry.bullets.iter().enumerate() {
            push(&format!("{base}.bullets[{j}]"), bullet);
        }
    }
    for (i, role) in doc.earlier_work.iter().enumerate() {
        let base = format!("earlier_work[{i}]");
        push(&format!("{base}.role"), &role.role);
        push(&format!("{base}.company"), &role.company);
        push(&format!("{base}.dates"), &role.dates);
    }
    for (i, project) in doc.projects.iter().enumerate() {
        let base = format!("projects[{i}]");
        push(&format!("{base}.name"), &project.name);
        push(&format!("{base}.summary"), &project.summary);
        push(&format!("{base}.url"), &project.url);
        for (j, item) in project.highlights.iter().enumerate() {
            push(&format!("{base}.highlights[{j}]"), item);
        }
        for (j, item) in project.tech.iter().enumerate() {
            push(&format!("{base}.tech[{j}]"), item);
        }
    }
    for (i, entry) in doc.education.iter().enumerate() {
        let base = format!("education[{i}]");
        push(&format!("{base}.institution"), &entry.institution);
        push(&format!("{base}.degree"), &entry.degree);
        push(&format!("{base}.location"), &entry.location);
        push(&format!("{base}.start"), &entry.start);
        push(&format!("{base}.end"), &entry.end);
        push(&format!("{base}.details"), &entry.details);
    }
    for (i, cert) in doc.certifications.iter().enumerate() {
        let base = format!("certifications[{i}]");
        push(&format!("{base}.name"), &cert.name);
        push(&format!("{base}.issuer"), &cert.issuer);
        push(&format!("{base}.date"), &cert.date);
        push(&format!("{base}.url"), &cert.url);
    }
    for (i, section) in doc.custom_sections.iter().enumerate() {
        let base = format!("custom_sections[{i}]");
        push(&format!("{base}.title"), &section.title);
        for (j, item) in section.items.iter().enumerate() {
            push(&format!("{base}.items[{j}]"), item);
        }
    }
    fields
}

struct Facts {
    numbers: BTreeSet<String>,
    companies: BTreeSet<String>,
    titles: BTreeSet<String>,
    dates: BTreeSet<String>,
    institutions: BTreeSet<String>,
    degrees: BTreeSet<String>,
    certifications: BTreeSet<String>,
    projects: BTreeSet<String>,
    emails: BTreeSet<String>,
    phones: BTreeSet<String>,
    websites: BTreeSet<String>,
    locations: BTreeSet<String>,
    profiles: BTreeSet<String>,
    skills: BTreeSet<String>,
    section_titles: BTreeSet<String>,
    section_items: BTreeSet<String>,
    project_summaries: BTreeSet<String>,
    project_highlights: BTreeSet<String>,
    project_tech: BTreeSet<String>,
    project_urls: BTreeSet<String>,
    education_locations: BTreeSet<String>,
    education_details: BTreeSet<String>,
    certification_urls: BTreeSet<String>,
}

fn add_if(set: &mut BTreeSet<String>, value: &str) {
    let value = norm(value);
    if !value.is_empty() {
        set.insert(value);
    }
}

fn facts_of(doc: &ResumeDocument) -> Facts {
    let mut numbers = BTreeSet::new();
    for (_, text) in text_fields(doc) {
        for n in numbers_in(&text) {
            numbers.insert(n);
        }
    }
    let mut facts = Facts {
        numbers,
        companies: BTreeSet::new(),
        titles: BTreeSet::new(),
        dates: BTreeSet::new(),
        institutions: BTreeSet::new(),
        degrees: BTreeSet::new(),
        certifications: BTreeSet::new(),
        projects: BTreeSet::new(),
        emails: BTreeSet::new(),
        phones: BTreeSet::new(),
        websites: BTreeSet::new(),
        locations: BTreeSet::new(),
        profiles: BTreeSet::new(),
        skills: BTreeSet::new(),
        section_titles: BTreeSet::new(),
        section_items: BTreeSet::new(),
        project_summaries: BTreeSet::new(),
        project_highlights: BTreeSet::new(),
        project_tech: BTreeSet::new(),
        project_urls: BTreeSet::new(),
        education_locations: BTreeSet::new(),
        education_details: BTreeSet::new(),
        certification_urls: BTreeSet::new(),
    };
    add_if(&mut facts.emails, &doc.basics.email);
    add_if(&mut facts.phones, &doc.basics.phone);
    add_if(&mut facts.websites, &doc.basics.website);
    add_if(&mut facts.locations, &doc.basics.location);
    for p in &doc.basics.profiles {
        add_if(&mut facts.profiles, &p.url);
        add_if(&mut facts.profiles, &p.network);
    }
    for e in &doc.experience {
        add_if(&mut facts.companies, &e.company);
        add_if(&mut facts.titles, &e.role);
        add_if(&mut facts.dates, &e.start);
        add_if(&mut facts.dates, &e.end);
    }
    for r in &doc.earlier_work {
        add_if(&mut facts.titles, &r.role);
        add_if(&mut facts.companies, &r.company);
        add_if(&mut facts.dates, &r.dates);
    }
    for p in &doc.projects {
        add_if(&mut facts.projects, &p.name);
        add_if(&mut facts.project_summaries, &p.summary);
        for item in &p.highlights {
            add_if(&mut facts.project_highlights, item);
        }
        for item in &p.tech {
            add_if(&mut facts.project_tech, item);
        }
        add_if(&mut facts.project_urls, &p.url);
    }
    for e in &doc.education {
        add_if(&mut facts.institutions, &e.institution);
        add_if(&mut facts.degrees, &e.degree);
        add_if(&mut facts.education_locations, &e.location);
        add_if(&mut facts.dates, &e.start);
        add_if(&mut facts.dates, &e.end);
        add_if(&mut facts.education_details, &e.details);
    }
    for c in &doc.certifications {
        add_if(&mut facts.certifications, &c.name);
        add_if(&mut facts.certifications, &c.issuer);
        add_if(&mut facts.dates, &c.date);
        add_if(&mut facts.certification_urls, &c.url);
    }
    for group in &doc.skills {
        add_if(&mut facts.skills, &group.name);
        for keyword in &group.keywords {
            add_if(&mut facts.skills, keyword);
        }
    }
    for section in &doc.custom_sections {
        add_if(&mut facts.section_titles, &section.title);
        for item in &section.items {
            add_if(&mut facts.section_items, item);
        }
    }
    facts
}

fn push_flag(
    flags: &mut Vec<GuardFlag>,
    seen: &mut BTreeSet<(String, String)>,
    kind: &str,
    path: &str,
    detail: &str,
    message: String,
) {
    let key = (kind.to_string(), norm(detail));
    if seen.insert(key) {
        flags.push(GuardFlag {
            kind: kind.to_string(),
            path: path.to_string(),
            message,
            detail: detail.trim().to_string(),
        });
    }
}

fn check_new_value(
    flags: &mut Vec<GuardFlag>,
    seen: &mut BTreeSet<(String, String)>,
    kind: &str,
    path: &str,
    value: &str,
    known: &BTreeSet<String>,
    label: &str,
) {
    let text = value.trim();
    if text.is_empty() || known.contains(&norm(text)) {
        return;
    }
    push_flag(
        flags,
        seen,
        kind,
        path,
        text,
        format!("The AI introduced a {label} that is not in your resume: “{text}”. Confirm it is correct."),
    );
}

/// Compare a proposed resume with the original and return every fact that the
/// proposal introduces or changes. An empty list means the proposal only
/// rewrote existing content.
pub fn check_proposal(original: &ResumeDocument, proposed: &ResumeDocument) -> Vec<GuardFlag> {
    let original_facts = facts_of(original);
    let mut flags: Vec<GuardFlag> = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();

    // New numbers anywhere in the proposed text.
    for (path, text) in text_fields(proposed) {
        for number in numbers_in(&text) {
            if !original_facts.numbers.contains(&number) {
                push_flag(
                    &mut flags,
                    &mut seen,
                    "number",
                    &path,
                    &number,
                    format!(
                        "The AI added a number that is not in your resume: “{number}”. Check that it is true."
                    ),
                );
            }
        }
    }

    // Name.
    let proposed_name = proposed.basics.name.trim();
    if !proposed_name.is_empty() && norm(proposed_name) != norm(&original.basics.name) {
        push_flag(
            &mut flags,
            &mut seen,
            "name",
            "basics.name",
            proposed_name,
            format!("The AI changed your name to “{proposed_name}”. Confirm it is correct."),
        );
    }

    // Headline.
    let proposed_headline = proposed.basics.headline.trim();
    if !proposed_headline.is_empty() && norm(proposed_headline) != norm(&original.basics.headline) {
        push_flag(
            &mut flags,
            &mut seen,
            "headline",
            "basics.headline",
            proposed_headline,
            format!(
                "The AI changed your headline to “{proposed_headline}”. Confirm it is correct."
            ),
        );
    }

    // Contact details.
    if !proposed.basics.email.trim().is_empty()
        && norm(&proposed.basics.email) != norm(&original.basics.email)
    {
        push_flag(
            &mut flags,
            &mut seen,
            "contact",
            "basics.email",
            &proposed.basics.email,
            format!(
                "The AI changed your email to “{}”. Confirm it is correct.",
                proposed.basics.email.trim()
            ),
        );
    }
    if !proposed.basics.phone.trim().is_empty()
        && norm(&proposed.basics.phone) != norm(&original.basics.phone)
    {
        push_flag(
            &mut flags,
            &mut seen,
            "contact",
            "basics.phone",
            &proposed.basics.phone,
            format!(
                "The AI changed your phone number to “{}”. Confirm it is correct.",
                proposed.basics.phone.trim()
            ),
        );
    }
    if !proposed.basics.website.trim().is_empty()
        && norm(&proposed.basics.website) != norm(&original.basics.website)
    {
        push_flag(
            &mut flags,
            &mut seen,
            "contact",
            "basics.website",
            &proposed.basics.website,
            format!(
                "The AI changed your website to “{}”. Confirm it is correct.",
                proposed.basics.website.trim()
            ),
        );
    }
    if !proposed.basics.location.trim().is_empty()
        && norm(&proposed.basics.location) != norm(&original.basics.location)
    {
        push_flag(
            &mut flags,
            &mut seen,
            "contact",
            "basics.location",
            &proposed.basics.location,
            format!(
                "The AI changed your location to “{}”. Confirm it is correct.",
                proposed.basics.location.trim()
            ),
        );
    }
    for (i, profile) in proposed.basics.profiles.iter().enumerate() {
        let known = original.basics.profiles.iter().find(|p| {
            norm(&p.url) == norm(&profile.url) && norm(&p.network) == norm(&profile.network)
        });
        if let Some(known) = known {
            if !profile.username.trim().is_empty()
                && norm(&profile.username) != norm(&known.username)
            {
                push_flag(
                    &mut flags,
                    &mut seen,
                    "contact",
                    &format!("basics.profiles[{i}].username"),
                    &profile.username,
                    format!(
                        "The AI changed your profile username to “{}”. Confirm it is correct.",
                        profile.username.trim()
                    ),
                );
            }
        } else if !profile.url.trim().is_empty() || !profile.username.trim().is_empty() {
            let detail = [profile.network.trim(), profile.username.trim(), profile.url.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            push_flag(
                &mut flags,
                &mut seen,
                "contact",
                &format!("basics.profiles[{i}].url"),
                &detail,
                format!("The AI changed your profile links: “{detail}”. Confirm it is correct."),
            );
        }
    }

    // Skills.
    for (i, group) in proposed.skills.iter().enumerate() {
        check_new_value(
            &mut flags,
            &mut seen,
            "skill",
            &format!("skills[{i}].name"),
            &group.name,
            &original_facts.skills,
            "skill group",
        );
        for (j, keyword) in group.keywords.iter().enumerate() {
            check_new_value(
                &mut flags,
                &mut seen,
                "skill",
                &format!("skills[{i}].keywords[{j}]"),
                keyword,
                &original_facts.skills,
                "skill",
            );
        }
    }

    // Work history.
    for (i, entry) in proposed.experience.iter().enumerate() {
        let base = format!("experience[{i}]");
        check_new_value(
            &mut flags,
            &mut seen,
            "employer",
            &format!("{base}.company"),
            &entry.company,
            &original_facts.companies,
            "employer",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "title",
            &format!("{base}.role"),
            &entry.role,
            &original_facts.titles,
            "job title",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("{base}.start"),
            &entry.start,
            &original_facts.dates,
            "date",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("{base}.end"),
            &entry.end,
            &original_facts.dates,
            "date",
        );
    }
    for (i, role) in proposed.earlier_work.iter().enumerate() {
        let base = format!("earlier_work[{i}]");
        check_new_value(
            &mut flags,
            &mut seen,
            "title",
            &format!("{base}.role"),
            &role.role,
            &original_facts.titles,
            "job title",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "employer",
            &format!("{base}.company"),
            &role.company,
            &original_facts.companies,
            "employer",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("{base}.dates"),
            &role.dates,
            &original_facts.dates,
            "date",
        );
    }
    for (i, project) in proposed.projects.iter().enumerate() {
        check_new_value(
            &mut flags,
            &mut seen,
            "project",
            &format!("projects[{i}].name"),
            &project.name,
            &original_facts.projects,
            "project",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "project",
            &format!("projects[{i}].summary"),
            &project.summary,
            &original_facts.project_summaries,
            "project summary",
        );
        for (j, item) in project.highlights.iter().enumerate() {
            check_new_value(
                &mut flags,
                &mut seen,
                "project",
                &format!("projects[{i}].highlights[{j}]"),
                item,
                &original_facts.project_highlights,
                "project highlight",
            );
        }
        for (j, item) in project.tech.iter().enumerate() {
            check_new_value(
                &mut flags,
                &mut seen,
                "project",
                &format!("projects[{i}].tech[{j}]"),
                item,
                &original_facts.project_tech,
                "project technology",
            );
        }
        check_new_value(
            &mut flags,
            &mut seen,
            "project",
            &format!("projects[{i}].url"),
            &project.url,
            &original_facts.project_urls,
            "project link",
        );
    }
    for (i, entry) in proposed.education.iter().enumerate() {
        check_new_value(
            &mut flags,
            &mut seen,
            "education",
            &format!("education[{i}].institution"),
            &entry.institution,
            &original_facts.institutions,
            "school",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "degree",
            &format!("education[{i}].degree"),
            &entry.degree,
            &original_facts.degrees,
            "degree",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("education[{i}].start"),
            &entry.start,
            &original_facts.dates,
            "date",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("education[{i}].end"),
            &entry.end,
            &original_facts.dates,
            "date",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "education",
            &format!("education[{i}].location"),
            &entry.location,
            &original_facts.education_locations,
            "school location",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "education",
            &format!("education[{i}].details"),
            &entry.details,
            &original_facts.education_details,
            "education detail",
        );
    }
    for (i, cert) in proposed.certifications.iter().enumerate() {
        check_new_value(
            &mut flags,
            &mut seen,
            "certification",
            &format!("certifications[{i}].name"),
            &cert.name,
            &original_facts.certifications,
            "certification",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "certification",
            &format!("certifications[{i}].issuer"),
            &cert.issuer,
            &original_facts.certifications,
            "certification",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "date",
            &format!("certifications[{i}].date"),
            &cert.date,
            &original_facts.dates,
            "date",
        );
        check_new_value(
            &mut flags,
            &mut seen,
            "certification",
            &format!("certifications[{i}].url"),
            &cert.url,
            &original_facts.certification_urls,
            "certification link",
        );
    }

    // Custom sections.
    for (i, section) in proposed.custom_sections.iter().enumerate() {
        check_new_value(
            &mut flags,
            &mut seen,
            "section",
            &format!("custom_sections[{i}].title"),
            &section.title,
            &original_facts.section_titles,
            "section title",
        );
        for (j, item) in section.items.iter().enumerate() {
            check_new_value(
                &mut flags,
                &mut seen,
                "section",
                &format!("custom_sections[{i}].items[{j}]"),
                item,
                &original_facts.section_items,
                "section item",
            );
        }
    }

    flags
}

/// A short, readable description of what changed between two resumes, for
/// example `summary changed`, `experience[0].bullets[2]: "old" -> "new"`.
pub fn describe_changes(original: &ResumeDocument, proposed: &ResumeDocument) -> Vec<String> {
    let Ok(a) = serde_json::to_value(original) else {
        return Vec::new();
    };
    let Ok(b) = serde_json::to_value(proposed) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    diff_values("", &a, &b, &mut out);
    out.truncate(80);
    out
}

fn brief(value: &Value) -> String {
    let text = match value {
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        other => other.to_string().split_whitespace().collect::<Vec<_>>().join(" "),
    };
    let mut short: String = text.chars().take(70).collect();
    if text.chars().count() > 70 {
        short.push('…');
    }
    short
}

fn diff_values(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            keys.extend(a.keys().map(String::as_str));
            keys.extend(b.keys().map(String::as_str));
            for key in keys {
                if matches!(key, "format_version" | "id" | "updated_at") {
                    continue;
                }
                let child = if path.is_empty() {
                    key.to_string()
                } else {
                    format!("{path}.{key}")
                };
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => diff_values(&child, x, y, out),
                    (None, Some(_)) => out.push(format!("{child} added")),
                    (Some(_), None) => out.push(format!("{child} removed")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            let common = a.len().min(b.len());
            for i in 0..common {
                diff_values(&format!("{path}[{i}]"), &a[i], &b[i], out);
            }
            for i in common..b.len() {
                out.push(format!("{path}[{i}] added"));
            }
            for i in common..a.len() {
                out.push(format!("{path}[{i}] removed"));
            }
        }
        (Value::String(x), Value::String(y)) => {
            out.push(format!("{path}: “{}” → “{}”", brief(&Value::String(x.clone())), brief(&Value::String(y.clone()))));
        }
        _ => {
            out.push(format!("{path}: {} → {}", brief(a), brief(b)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Basics, Certification, CustomSection, EducationEntry, ExperienceEntry, Profile,
        ProjectEntry, SkillGroup,
    };

    fn sample() -> ResumeDocument {
        let mut doc = ResumeDocument::new("Sample");
        doc.basics = Basics {
            name: "Alex Sample".into(),
            headline: "Software Engineer".into(),
            email: "alex@example.com".into(),
            phone: "+1 555 0100".into(),
            location: "Sampletown, PA".into(),
            website: "example.com".into(),
            profiles: vec![Profile {
                network: "GitHub".into(),
                username: "alexsample".into(),
                url: "https://github.com/alexsample".into(),
            }],
        };
        doc.summary = "Builds web apps and tests them carefully.".into();
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Sample Corp".into(),
            role: "Software Developer".into(),
            start: "2021".into(),
            end: "present".into(),
            is_current: true,
            bullets: vec!["Built a web app used by 100+ people.".into()],
            ..Default::default()
        });
        doc.projects.push(ProjectEntry {
            id: "p1".into(),
            name: "Sample Project".into(),
            summary: "A small tool.".into(),
            ..Default::default()
        });
        doc.education.push(EducationEntry {
            id: "ed1".into(),
            institution: "Sample High School".into(),
            degree: "High school diploma".into(),
            end: "2015".into(),
            ..Default::default()
        });
        doc
    }

    #[test]
    fn a_rewording_with_no_new_facts_passes() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.summary =
            "Ships full-stack web apps and writes careful tests for each one.".into();
        proposed.experience[0].bullets[0] =
            "Designed and shipped a web app used by 100+ people.".into();
        assert!(check_proposal(&original, &proposed).is_empty());
    }

    #[test]
    fn a_new_number_is_flagged() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.experience[0].bullets[0] =
            "Built a web app used by 500+ people and cut costs by 40%.".into();
        let flags = check_proposal(&original, &proposed);
        let numbers: Vec<&str> = flags
            .iter()
            .filter(|f| f.kind == "number")
            .map(|f| f.detail.as_str())
            .collect();
        assert!(numbers.contains(&"500"));
        assert!(numbers.contains(&"40"));
        // The existing 100 is not flagged.
        assert!(!numbers.contains(&"100"));
    }

    #[test]
    fn a_thousands_separator_number_is_flagged_once() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.summary = "Served 8,720 customers.".into();
        let flags = check_proposal(&original, &proposed);
        let numbers: Vec<&str> = flags
            .iter()
            .filter(|f| f.kind == "number")
            .map(|f| f.detail.as_str())
            .collect();
        assert_eq!(numbers, vec!["8720"]);
    }

    #[test]
    fn new_employer_title_date_and_degree_are_flagged() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.experience[0].company = "Big New Company".into();
        proposed.experience[0].role = "Senior Engineer".into();
        proposed.experience[0].start = "2019".into();
        proposed.education[0].degree = "Bachelor of Science".into();
        proposed.education[0].institution = "Sample University".into();
        proposed.certifications.push(Certification {
            name: "Sample Certificate".into(),
            issuer: "Sample Institute".into(),
            date: "2024".into(),
            ..Default::default()
        });
        let flags = check_proposal(&original, &proposed);
        for kind in ["employer", "title", "date", "degree", "education", "certification"] {
            assert!(
                flags.iter().any(|f| f.kind == kind),
                "expected a {kind} flag, got {flags:?}"
            );
        }
    }

    #[test]
    fn new_contact_project_and_name_are_flagged() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.basics.name = "Alex Q. Sample".into();
        proposed.basics.email = "new@example.com".into();
        proposed.basics.profiles.push(Profile {
            network: "LinkedIn".into(),
            username: "alex".into(),
            url: "https://linkedin.com/in/alex".into(),
        });
        proposed.projects.push(ProjectEntry {
            id: "p2".into(),
            name: "Made Up Project".into(),
            ..Default::default()
        });
        let flags = check_proposal(&original, &proposed);
        for kind in ["name", "contact", "project"] {
            assert!(
                flags.iter().any(|f| f.kind == kind),
                "expected a {kind} flag, got {flags:?}"
            );
        }
    }

    #[test]
    fn removing_an_entry_is_not_a_fabrication() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.projects.clear();
        assert!(check_proposal(&original, &proposed).is_empty());
    }

    #[test]
    fn describe_changes_lists_edits_and_skips_metadata() {
        let original = sample();
        let mut proposed = original.clone();
        proposed.id = "different-id".into();
        proposed.updated_at = "2099-01-01T00:00:00Z".into();
        proposed.summary = "Shorter summary.".into();
        proposed.projects.push(ProjectEntry {
            id: "p2".into(),
            name: "Second Project".into(),
            ..Default::default()
        });
        let changes = describe_changes(&original, &proposed);
        assert!(changes.iter().any(|c| c.starts_with("summary:")));
        assert!(changes.iter().any(|c| c == "projects[1] added"));
        assert!(!changes.iter().any(|c| c.contains("id") || c.contains("updated_at")));
    }

    fn sample_with_details() -> ResumeDocument {
        let mut doc = sample();
        doc.skills.push(SkillGroup {
            name: "Languages".into(),
            keywords: vec!["Rust".into(), "Go".into()],
        });
        doc.projects[0] = ProjectEntry {
            id: "p1".into(),
            name: "Sample Project".into(),
            summary: "A small tool.".into(),
            highlights: vec!["Loads fast.".into()],
            tech: vec!["Rust".into()],
            url: "https://example.com/project-one".into(),
        };
        doc.education[0].location = "Sampletown, PA".into();
        doc.education[0].details = "Graduated with honors.".into();
        doc.certifications.push(Certification {
            name: "Sample Certificate".into(),
            issuer: "Sample Institute".into(),
            date: "2024".into(),
            url: "https://example.com/cert/one".into(),
        });
        doc.custom_sections.push(CustomSection {
            id: "c1".into(),
            title: "Volunteering".into(),
            items: vec!["Helped at a local food bank.".into()],
        });
        doc
    }

    #[test]
    fn an_added_skill_keyword_is_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.skills[0].keywords.push("Kubernetes".into());
        let flags = check_proposal(&original, &proposed);
        assert_eq!(flags.len(), 1, "got {flags:?}");
        assert_eq!(flags[0].kind, "skill");
        assert_eq!(flags[0].path, "skills[0].keywords[2]");
        assert_eq!(flags[0].detail, "Kubernetes");
        assert!(flags[0].message.starts_with("The AI "));
    }

    #[test]
    fn an_added_skill_group_name_is_flagged_once() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.skills.push(SkillGroup {
            name: "Cloud".into(),
            keywords: vec!["Rust".into()],
        });
        let flags = check_proposal(&original, &proposed);
        assert_eq!(flags.len(), 1, "got {flags:?}");
        assert_eq!(flags[0].kind, "skill");
        assert_eq!(flags[0].path, "skills[1].name");
        assert_eq!(flags[0].detail, "Cloud");
    }

    #[test]
    fn unchanged_and_reordered_skills_are_not_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.skills[0].keywords = vec!["Go".into(), "Rust".into()];
        proposed.skills[0].name = "  languages ".into();
        assert!(check_proposal(&original, &proposed).is_empty());
    }

    #[test]
    fn an_added_custom_section_item_and_changed_title_are_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.custom_sections[0].title = "Community Work".into();
        proposed.custom_sections[0]
            .items
            .push("Organized a charity run.".into());
        let flags = check_proposal(&original, &proposed);
        assert!(
            flags
                .iter()
                .any(|f| f.kind == "section"
                    && f.path == "custom_sections[0].title"
                    && f.detail == "Community Work"),
            "got {flags:?}"
        );
        assert!(
            flags.iter().any(|f| f.kind == "section"
                && f.path == "custom_sections[0].items[1]"
                && f.detail == "Organized a charity run."),
            "got {flags:?}"
        );
        assert!(!flags.iter().any(|f| f.detail == "Helped at a local food bank."));
    }

    #[test]
    fn a_changed_headline_is_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.basics.headline = "Senior Software Engineer".into();
        let flags = check_proposal(&original, &proposed);
        assert_eq!(flags.len(), 1, "got {flags:?}");
        assert_eq!(flags[0].kind, "headline");
        assert_eq!(flags[0].path, "basics.headline");
        assert_eq!(flags[0].detail, "Senior Software Engineer");
    }

    #[test]
    fn changed_project_details_are_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.projects[0].summary = "A small tool for large teams.".into();
        proposed.projects[0]
            .highlights
            .push("Ships updates every week.".into());
        proposed.projects[0].tech.push("Kubernetes".into());
        proposed.projects[0].url = "https://example.com/project-two".into();
        let flags = check_proposal(&original, &proposed);
        for (path, detail) in [
            ("projects[0].summary", "A small tool for large teams."),
            ("projects[0].highlights[1]", "Ships updates every week."),
            ("projects[0].tech[1]", "Kubernetes"),
            ("projects[0].url", "https://example.com/project-two"),
        ] {
            assert!(
                flags
                    .iter()
                    .any(|f| f.kind == "project" && f.path == path && f.detail == detail),
                "expected {path} flag, got {flags:?}"
            );
        }
        assert!(!flags.iter().any(|f| f.detail == "Loads fast."));
        assert!(!flags.iter().any(|f| f.detail == "Rust"));
        assert!(!flags.iter().any(|f| f.detail == "https://example.com/project-one"));
    }

    #[test]
    fn changed_education_location_and_details_are_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.education[0].location = "Othertown, NY".into();
        proposed.education[0].details = "Graduated with honors. Led the robotics club.".into();
        let flags = check_proposal(&original, &proposed);
        assert!(
            flags.iter().any(|f| f.kind == "education"
                && f.path == "education[0].location"
                && f.detail == "Othertown, NY"),
            "got {flags:?}"
        );
        assert!(
            flags.iter().any(|f| f.kind == "education"
                && f.path == "education[0].details"
                && f.detail == "Graduated with honors. Led the robotics club."),
            "got {flags:?}"
        );
        assert!(!flags.iter().any(|f| f.detail == "Sampletown, PA"));
        assert!(!flags.iter().any(|f| f.detail == "Graduated with honors."));
    }

    #[test]
    fn a_changed_certification_url_is_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.certifications[0].url = "https://example.com/cert/two".into();
        let flags = check_proposal(&original, &proposed);
        assert_eq!(flags.len(), 1, "got {flags:?}");
        assert_eq!(flags[0].kind, "certification");
        assert_eq!(flags[0].path, "certifications[0].url");
        assert_eq!(flags[0].detail, "https://example.com/cert/two");
    }

    #[test]
    fn a_changed_profile_username_with_same_link_is_flagged() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.basics.profiles[0].username = "alex-new".into();
        let flags = check_proposal(&original, &proposed);
        assert_eq!(flags.len(), 1, "got {flags:?}");
        assert_eq!(flags[0].kind, "contact");
        assert_eq!(flags[0].path, "basics.profiles[0].username");
        assert_eq!(flags[0].detail, "alex-new");
    }

    #[test]
    fn a_rewording_of_existing_content_does_not_flag_the_guarded_details() {
        let original = sample_with_details();
        let mut proposed = original.clone();
        proposed.summary = "Writes careful tests and ships full-stack web apps.".into();
        proposed.experience[0].bullets[0] = "Shipped a web app that 100+ people use.".into();
        proposed.skills[0].keywords = vec!["Go".into(), "Rust".into()];
        proposed.projects[0].highlights[0] = "Loads  fast.".into();
        proposed.education[0].details = "  Graduated   with honors. ".into();
        let flags = check_proposal(&original, &proposed);
        assert!(flags.is_empty(), "got {flags:?}");
    }
}
