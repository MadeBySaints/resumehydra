//! Markdown export. Clean single-column text that reads well in any Markdown
//! viewer and is easy for a person to copy and edit.

use crate::model::{ExperienceEntry, ResumeDocument};

/// Collapse runs of whitespace (including newlines) into single spaces.
fn clean(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn section_title<'a>(custom: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn push_section(out: &mut Vec<String>, title: &str, body: Vec<String>) {
    if body.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(String::new());
    }
    out.push(format!("## {title}"));
    out.push(String::new());
    out.extend(body);
}

fn contact_line(doc: &ResumeDocument) -> String {
    let b = &doc.basics;
    let mut parts: Vec<String> = Vec::new();
    for value in [&b.location, &b.phone, &b.email, &b.website] {
        let value = clean(value);
        if !value.is_empty() {
            parts.push(value);
        }
    }
    for profile in &b.profiles {
        let url = clean(&profile.url);
        let value = if url.is_empty() {
            clean(&profile.username)
        } else {
            url
        };
        if !value.is_empty() {
            parts.push(value);
        }
    }
    parts.join(" | ")
}

fn date_range(entry: &ExperienceEntry) -> String {
    let start = clean(&entry.start);
    let end = clean(&entry.end);
    let current = entry.is_current || end.eq_ignore_ascii_case("present");
    if current {
        if start.is_empty() {
            "present".to_string()
        } else {
            format!("{start} to present")
        }
    } else {
        match (start.is_empty(), end.is_empty()) {
            (true, true) => String::new(),
            (false, true) => start,
            (true, false) => end,
            (false, false) => format!("{start} to {end}"),
        }
    }
}

fn job_header(role: &str, company: &str) -> String {
    let role = clean(role);
    let company = clean(company);
    match (role.is_empty(), company.is_empty()) {
        (true, true) => String::new(),
        (false, true) => role,
        (true, false) => company,
        (false, false) => format!("{role}, {company}"),
    }
}

fn date_span(start: &str, end: &str) -> String {
    let start = clean(start);
    let end = clean(end);
    match (start.is_empty(), end.is_empty()) {
        (true, true) => String::new(),
        (false, true) => start,
        (true, false) => end,
        (false, false) => format!("{start} to {end}"),
    }
}

/// Render the document as Markdown.
pub fn render(doc: &ResumeDocument) -> String {
    let mut out: Vec<String> = Vec::new();
    let b = &doc.basics;

    let name = clean(&b.name);
    if !name.is_empty() {
        out.push(format!("# {name}"));
    }
    let headline = clean(&b.headline);
    if !headline.is_empty() {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(headline);
    }
    let contact = contact_line(doc);
    if !contact.is_empty() {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(contact);
    }

    // Summary
    let mut summary_body: Vec<String> = Vec::new();
    for paragraph in doc.summary.split("\n\n") {
        let paragraph = clean(paragraph);
        if paragraph.is_empty() {
            continue;
        }
        if !summary_body.is_empty() {
            summary_body.push(String::new());
        }
        summary_body.push(paragraph);
    }
    push_section(
        &mut out,
        section_title(&doc.headings.summary, "Summary"),
        summary_body,
    );

    // Skills
    let mut skills_body: Vec<String> = Vec::new();
    for group in &doc.skills {
        let name = clean(&group.name);
        let keywords: Vec<String> = group
            .keywords
            .iter()
            .map(|k| clean(k))
            .filter(|k| !k.is_empty())
            .collect();
        match (name.is_empty(), keywords.is_empty()) {
            (true, true) => {}
            (true, false) => skills_body.push(format!("- {}", keywords.join(", "))),
            (false, true) => skills_body.push(format!("- **{name}**")),
            (false, false) => {
                skills_body.push(format!("- **{name}:** {}", keywords.join(", ")));
            }
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.skills, "Skills"),
        skills_body,
    );

    // Experience
    let mut experience_body: Vec<String> = Vec::new();
    for entry in &doc.experience {
        if !experience_body.is_empty() {
            experience_body.push(String::new());
        }
        let header = job_header(&entry.role, &entry.company);
        if !header.is_empty() {
            experience_body.push(format!("### {header}"));
        }
        let dates = date_range(entry);
        let location = clean(&entry.location);
        let meta = match (dates.is_empty(), location.is_empty()) {
            (true, true) => String::new(),
            (false, true) => format!("*{dates}*"),
            (true, false) => format!("*{location}*"),
            (false, false) => format!("*{dates} · {location}*"),
        };
        if !meta.is_empty() {
            experience_body.push(meta);
        }
        let summary = clean(&entry.summary);
        if !summary.is_empty() {
            experience_body.push(summary);
        }
        for bullet in &entry.bullets {
            let bullet = clean(bullet);
            if !bullet.is_empty() {
                experience_body.push(format!("- {bullet}"));
            }
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.experience, "Experience"),
        experience_body,
    );

    // Earlier work
    let mut earlier_body: Vec<String> = Vec::new();
    for role in &doc.earlier_work {
        let role_name = clean(&role.role);
        let company = clean(&role.company);
        let dates = clean(&role.dates);
        let mut line = match (role_name.is_empty(), company.is_empty()) {
            (true, true) => String::new(),
            (false, true) => role_name,
            (true, false) => company,
            (false, false) => format!("{role_name}, {company}"),
        };
        if !dates.is_empty() {
            if line.is_empty() {
                line = dates;
            } else {
                line = format!("{line} — {dates}");
            }
        }
        if !line.is_empty() {
            earlier_body.push(format!("- {line}"));
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.earlier_work, "Earlier Work"),
        earlier_body,
    );

    // Projects
    let mut projects_body: Vec<String> = Vec::new();
    for project in &doc.projects {
        if !projects_body.is_empty() {
            projects_body.push(String::new());
        }
        let name = clean(&project.name);
        let url = clean(&project.url);
        let header = match (name.is_empty(), url.is_empty()) {
            (false, true) => format!("### {name}"),
            (false, false) => format!("### {name} ({url})"),
            (true, false) => format!("### {url}"),
            (true, true) => String::new(),
        };
        if !header.is_empty() {
            projects_body.push(header);
        }
        let summary = clean(&project.summary);
        if !summary.is_empty() {
            projects_body.push(summary);
        }
        let tech: Vec<String> = project
            .tech
            .iter()
            .map(|t| clean(t))
            .filter(|t| !t.is_empty())
            .collect();
        if !tech.is_empty() {
            projects_body.push(format!("**Tech:** {}", tech.join(", ")));
        }
        for highlight in &project.highlights {
            let highlight = clean(highlight);
            if !highlight.is_empty() {
                projects_body.push(format!("- {highlight}"));
            }
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.projects, "Projects"),
        projects_body,
    );

    // Education
    let mut education_body: Vec<String> = Vec::new();
    for entry in &doc.education {
        let degree = clean(&entry.degree);
        let institution = clean(&entry.institution);
        let mut line = match (degree.is_empty(), institution.is_empty()) {
            (true, true) => String::new(),
            (false, true) => degree,
            (true, false) => institution,
            (false, false) => format!("{degree}, {institution}"),
        };
        let dates = date_span(&entry.start, &entry.end);
        if !dates.is_empty() {
            if line.is_empty() {
                line = dates;
            } else {
                line = format!("{line} ({dates})");
            }
        }
        let details = clean(&entry.details);
        if !details.is_empty() {
            if line.is_empty() {
                line = details;
            } else {
                line = format!("{line} — {details}");
            }
        }
        if !line.is_empty() {
            education_body.push(format!("- {line}"));
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.education, "Education"),
        education_body,
    );

    // Certifications
    let mut certifications_body: Vec<String> = Vec::new();
    for cert in &doc.certifications {
        let name = clean(&cert.name);
        let issuer = clean(&cert.issuer);
        let date = clean(&cert.date);
        let url = clean(&cert.url);
        let mut line = match (name.is_empty(), issuer.is_empty()) {
            (true, true) => String::new(),
            (false, true) => name,
            (true, false) => issuer,
            (false, false) => format!("**{name}** — {issuer}"),
        };
        if !date.is_empty() {
            if line.is_empty() {
                line = date;
            } else {
                line = format!("{line} ({date})");
            }
        }
        if !url.is_empty() {
            if line.is_empty() {
                line = url;
            } else {
                line = format!("{line} — {url}");
            }
        }
        if !line.is_empty() {
            certifications_body.push(format!("- {line}"));
        }
    }
    push_section(
        &mut out,
        section_title(&doc.headings.certifications, "Certifications"),
        certifications_body,
    );

    // Custom sections
    for section in &doc.custom_sections {
        let items: Vec<String> = section
            .items
            .iter()
            .map(|item| clean(item))
            .filter(|item| !item.is_empty())
            .map(|item| format!("- {item}"))
            .collect();
        let title = clean(&section.title);
        let title = if title.is_empty() {
            "Additional".to_string()
        } else {
            title
        };
        push_section(&mut out, &title, items);
    }

    if out.is_empty() {
        return String::new();
    }
    let mut text = out.join("\n");
    while text.ends_with('\n') {
        text.pop();
    }
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn sample() -> ResumeDocument {
        let mut doc = ResumeDocument::new("Alex Rivera resume");
        doc.basics.name = "Alex Rivera".into();
        doc.basics.headline = "Backend Developer".into();
        doc.basics.location = "Erie, PA".into();
        doc.basics.email = "alex@example.com".into();
        doc.basics.phone = "555-0100".into();
        doc.basics.website = "alex.example".into();
        doc.basics.profiles.push(Profile {
            network: "GitHub".into(),
            username: "alexr".into(),
            url: "github.com/alexr".into(),
        });
        doc.summary = "Builds small reliable services.\n\nLikes clear tests.".into();
        doc.skills.push(SkillGroup {
            name: "Languages".into(),
            keywords: vec!["Rust".into(), "SQL".into()],
        });
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Example Works".into(),
            role: "Software Developer".into(),
            location: "Remote".into(),
            start: "2021".into(),
            end: String::new(),
            is_current: true,
            summary: "Builds internal tools.".into(),
            bullets: vec!["Built a small reporting service.".into()],
        });
        doc.experience.push(ExperienceEntry {
            id: "e2".into(),
            company: "Old Mill".into(),
            role: "Junior Developer".into(),
            start: "2019".into(),
            end: "2021".into(),
            ..Default::default()
        });
        doc.earlier_work.push(EarlierRole {
            role: "Technician".into(),
            company: "River Co".into(),
            dates: "2016 to 2019".into(),
        });
        doc.education.push(EducationEntry {
            institution: "Example College".into(),
            degree: "Associate degree".into(),
            end: "2016".into(),
            ..Default::default()
        });
        doc
    }

    #[test]
    fn renders_header_and_sections() {
        let md = render(&sample());
        assert!(md.starts_with("# Alex Rivera\n"));
        assert!(md.contains("Backend Developer"));
        assert!(md.contains("Erie, PA | 555-0100 | alex@example.com | alex.example | github.com/alexr"));
        assert!(md.contains("## Summary\n\nBuilds small reliable services.\n\nLikes clear tests."));
        assert!(md.contains("## Skills\n\n- **Languages:** Rust, SQL"));
        assert!(md.contains("### Software Developer, Example Works\n*2021 to present · Remote*"));
        assert!(md.contains("- Built a small reporting service."));
        assert!(md.contains("### Junior Developer, Old Mill\n*2019 to 2021*"));
        assert!(md.contains("## Earlier Work\n\n- Technician, River Co — 2016 to 2019"));
        assert!(md.contains("## Education\n\n- Associate degree, Example College (2016)"));
        assert!(md.ends_with('\n'));
        assert!(!md.ends_with("\n\n"));
    }

    #[test]
    fn omits_empty_sections_and_respects_custom_headings() {
        let mut doc = ResumeDocument::new("Blank");
        doc.basics.name = "Sam Example".into();
        doc.headings.summary = "Profile".into();
        doc.summary = "One line.".into();
        let md = render(&doc);
        assert!(md.contains("## Profile"));
        assert!(!md.contains("## Skills"));
        assert!(!md.contains("## Experience"));
        assert!(!md.contains("## Education"));
        assert!(!md.contains("## Certifications"));
    }

    #[test]
    fn empty_document_renders_empty_string() {
        assert_eq!(render(&ResumeDocument::default()), "");
    }

    #[test]
    fn renders_projects_certifications_and_custom_sections() {
        let mut doc = ResumeDocument::new("Extra");
        doc.projects.push(ProjectEntry {
            id: "p1".into(),
            name: "Widget".into(),
            summary: "A small widget.".into(),
            highlights: vec!["Handled 10 forms.".into()],
            tech: vec!["Rust".into(), "SQLite".into()],
            url: "widget.example".into(),
        });
        doc.certifications.push(Certification {
            name: "First Aid".into(),
            issuer: "Red Cross".into(),
            date: "2020".into(),
            ..Default::default()
        });
        doc.custom_sections.push(CustomSection {
            id: "c1".into(),
            title: "Volunteering".into(),
            items: vec!["Food bank on weekends.".into()],
        });
        let md = render(&doc);
        assert!(md.contains("### Widget (widget.example)"));
        assert!(md.contains("**Tech:** Rust, SQLite"));
        assert!(md.contains("- **First Aid** — Red Cross (2020)"));
        assert!(md.contains("## Volunteering\n\n- Food bank on weekends."));
    }
}
