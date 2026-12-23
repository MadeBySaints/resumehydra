//! Plain-text export. No Markdown or HTML syntax, so it pastes cleanly into
//! web forms and older applicant tracking systems. Non-Latin text is kept
//! as-is.

use crate::model::{ExperienceEntry, ResumeDocument};

fn clean(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn section_title<'a>(custom: &'a str, fallback: &'a str) -> String {
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        fallback.to_uppercase()
    } else {
        trimmed.to_uppercase()
    }
}

fn push_section(out: &mut Vec<String>, title: &str, body: Vec<String>) {
    if body.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(String::new());
    }
    out.push(title.to_uppercase());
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

/// Render the document as plain text.
pub fn render(doc: &ResumeDocument) -> String {
    let mut out: Vec<String> = Vec::new();
    let b = &doc.basics;

    let name = clean(&b.name);
    if !name.is_empty() {
        out.push(name);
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
        &section_title(&doc.headings.summary, "Summary"),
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
            (false, true) => skills_body.push(format!("- {name}")),
            (false, false) => skills_body.push(format!("- {name}: {}", keywords.join(", "))),
        }
    }
    push_section(
        &mut out,
        &section_title(&doc.headings.skills, "Skills"),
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
            experience_body.push(header);
        }
        let dates = date_range(entry);
        let location = clean(&entry.location);
        let meta = match (dates.is_empty(), location.is_empty()) {
            (true, true) => String::new(),
            (false, true) => dates,
            (true, false) => location,
            (false, false) => format!("{dates} | {location}"),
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
        &section_title(&doc.headings.experience, "Experience"),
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
        &section_title(&doc.headings.earlier_work, "Earlier Work"),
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
            (false, true) => name,
            (false, false) => format!("{name} ({url})"),
            (true, false) => url,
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
            projects_body.push(format!("Tech: {}", tech.join(", ")));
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
        &section_title(&doc.headings.projects, "Projects"),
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
        &section_title(&doc.headings.education, "Education"),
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
            (false, false) => format!("{name} — {issuer}"),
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
        &section_title(&doc.headings.certifications, "Certifications"),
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
        push_section(&mut out, &title.to_uppercase(), items);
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
        let mut doc = ResumeDocument::new("Zoë Łukasz");
        doc.basics.name = "Zoë Łukasz".into();
        doc.basics.headline = "Data Analyst".into();
        doc.basics.email = "zoe@example.org".into();
        doc.summary = "Reads numbers carefully.".into();
        doc.skills.push(SkillGroup {
            name: "Tools".into(),
            keywords: vec!["SQL".into(), "Python".into()],
        });
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Northwind Desk".into(),
            role: "Analyst".into(),
            start: "2020".into(),
            end: "2023".into(),
            bullets: vec!["Made weekly reports faster.".into()],
            ..Default::default()
        });
        doc.education.push(EducationEntry {
            institution: "Lakeside School".into(),
            degree: "Certificate".into(),
            end: "2019".into(),
            ..Default::default()
        });
        doc
    }

    #[test]
    fn plain_text_has_no_markup_and_keeps_unicode() {
        let text = render(&sample());
        assert!(text.starts_with("Zoë Łukasz\n\nData Analyst\n"));
        assert!(text.contains("\nSUMMARY\n\nReads numbers carefully."));
        assert!(text.contains("\nSKILLS\n\n- Tools: SQL, Python"));
        assert!(text.contains("\nEXPERIENCE\n\nAnalyst, Northwind Desk\n2020 to 2023\n- Made weekly reports faster."));
        assert!(text.contains("\nEDUCATION\n\n- Certificate, Lakeside School (2019)"));
        assert!(!text.contains('#'));
        assert!(!text.contains("**"));
        assert!(!text.contains("<"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn empty_document_renders_empty_string() {
        assert_eq!(render(&ResumeDocument::default()), "");
    }
}
