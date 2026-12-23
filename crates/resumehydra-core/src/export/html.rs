//! Self-contained HTML export: one file, inline CSS, no scripts and no
//! external requests. Usable from disk, as a personal page, or printed to
//! PDF by a browser. The paper is plain white with dark ink.

use std::fmt::Write as _;

use crate::model::{ExperienceEntry, ResumeDocument};

const STYLE: &str = r#"
:root { color-scheme: light; }
* { box-sizing: border-box; }
html { background: #eeeeee; }
body {
  margin: 0;
  padding: 28px 14px;
  font-family: Calibri, Carlito, "Segoe UI", Arial, Helvetica, sans-serif;
  font-size: 10.5pt;
  line-height: 1.38;
  color: #1a1a1a;
}
main.resume {
  max-width: 8.5in;
  margin: 0 auto;
  padding: 0.6in 0.7in;
  background: #ffffff;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
}
header { margin: 0 0 12px; }
h1 { font-size: 22pt; line-height: 1.15; margin: 0 0 2px; font-weight: 700; }
.headline { font-size: 11.5pt; font-weight: 600; margin: 0 0 4px; }
.contact { margin: 0; color: #333333; overflow-wrap: anywhere; }
h2 {
  font-size: 12.5pt;
  margin: 15px 0 6px;
  padding-bottom: 2px;
  border-bottom: 1px solid #333333;
  font-weight: 700;
}
h3 { font-size: 11pt; margin: 0; }
.entry { margin: 0 0 10px; }
.entry:last-child { margin-bottom: 0; }
.entry-head {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: baseline;
  gap: 2px 12px;
}
.dates { font-style: italic; white-space: nowrap; }
.meta { margin: 1px 0 0; font-style: italic; color: #333333; }
p { margin: 2px 0; }
ul { margin: 4px 0 0; padding-left: 18px; }
li { margin: 0 0 2px; }
@media print {
  @page { size: letter; margin: 0.6in 0.7in; }
  html, body { background: #ffffff; }
  body { padding: 0; }
  main.resume { max-width: none; padding: 0; box-shadow: none; }
}
"#;

fn esc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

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

fn open_section(out: &mut String, title: &str) {
    let _ = writeln!(out, "<section>");
    let _ = writeln!(out, "<h2>{}</h2>", esc(title));
}

fn close_section(out: &mut String) {
    let _ = writeln!(out, "</section>");
}

/// Render the document as one self-contained HTML file.
pub fn render(doc: &ResumeDocument) -> String {
    let b = &doc.basics;
    let name = clean(&b.name);
    let page_title = if !name.is_empty() {
        format!("{name} — Resume")
    } else if !clean(&doc.title).is_empty() {
        clean(&doc.title)
    } else {
        "Resume".to_string()
    };
    let author = name.as_str();

    let mut out = String::new();
    let _ = writeln!(out, "<!doctype html>");
    let _ = writeln!(out, "<html lang=\"en\">");
    let _ = writeln!(out, "<head>");
    let _ = writeln!(out, "<meta charset=\"utf-8\">");
    let _ = writeln!(
        out,
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
    );
    let _ = writeln!(out, "<title>{}</title>", esc(&page_title));
    let _ = writeln!(out, "<meta name=\"author\" content=\"{}\">", esc(author));
    let _ = writeln!(out, "<style>{STYLE}</style>");
    let _ = writeln!(out, "</head>");
    let _ = writeln!(out, "<body>");
    let _ = writeln!(out, "<main class=\"resume\">");

    // Header
    if !name.is_empty() || !clean(&b.headline).is_empty() || !contact_line(doc).is_empty() {
        let _ = writeln!(out, "<header>");
        if !name.is_empty() {
            let _ = writeln!(out, "<h1>{}</h1>", esc(&name));
        }
        let headline = clean(&b.headline);
        if !headline.is_empty() {
            let _ = writeln!(out, "<p class=\"headline\">{}</p>", esc(&headline));
        }
        let contact = contact_line(doc);
        if !contact.is_empty() {
            let _ = writeln!(out, "<p class=\"contact\">{}</p>", esc(&contact));
        }
        let _ = writeln!(out, "</header>");
    }

    // Summary
    let paragraphs: Vec<String> = doc
        .summary
        .split("\n\n")
        .map(clean)
        .filter(|p| !p.is_empty())
        .collect();
    if !paragraphs.is_empty() {
        open_section(
            &mut out,
            section_title(&doc.headings.summary, "Summary"),
        );
        for paragraph in paragraphs {
            let _ = writeln!(out, "<p>{}</p>", esc(&paragraph));
        }
        close_section(&mut out);
    }

    // Skills
    let mut skill_items = String::new();
    for group in &doc.skills {
        let group_name = clean(&group.name);
        let keywords: Vec<String> = group
            .keywords
            .iter()
            .map(|k| clean(k))
            .filter(|k| !k.is_empty())
            .collect();
        if group_name.is_empty() && keywords.is_empty() {
            continue;
        }
        let _ = write!(skill_items, "<li>");
        if !group_name.is_empty() {
            let _ = write!(skill_items, "<strong>{}", esc(&group_name));
            if !keywords.is_empty() {
                let _ = write!(skill_items, ":");
            }
            let _ = write!(skill_items, "</strong>");
            if !keywords.is_empty() {
                let _ = write!(skill_items, " {}", esc(&keywords.join(", ")));
            }
        } else {
            let _ = write!(skill_items, "{}", esc(&keywords.join(", ")));
        }
        let _ = writeln!(skill_items, "</li>");
    }
    if !skill_items.is_empty() {
        open_section(&mut out, section_title(&doc.headings.skills, "Skills"));
        let _ = writeln!(out, "<ul>{skill_items}</ul>");
        close_section(&mut out);
    }

    // Experience
    let mut experience = String::new();
    for entry in &doc.experience {
        let header = job_header(&entry.role, &entry.company);
        let dates = date_range(entry);
        let location = clean(&entry.location);
        let summary = clean(&entry.summary);
        let bullets: Vec<String> = entry
            .bullets
            .iter()
            .map(|x| clean(x))
            .filter(|x| !x.is_empty())
            .collect();
        if header.is_empty() && dates.is_empty() && summary.is_empty() && bullets.is_empty() {
            continue;
        }
        let _ = writeln!(experience, "<article class=\"entry\">");
        let _ = writeln!(experience, "<div class=\"entry-head\">");
        if !header.is_empty() {
            let _ = writeln!(experience, "<h3>{}</h3>", esc(&header));
        }
        if !dates.is_empty() {
            let _ = writeln!(experience, "<span class=\"dates\">{}</span>", esc(&dates));
        }
        let _ = writeln!(experience, "</div>");
        if !location.is_empty() {
            let _ = writeln!(experience, "<p class=\"meta\">{}</p>", esc(&location));
        }
        if !summary.is_empty() {
            let _ = writeln!(experience, "<p>{}</p>", esc(&summary));
        }
        if !bullets.is_empty() {
            let _ = writeln!(experience, "<ul>");
            for bullet in bullets {
                let _ = writeln!(experience, "<li>{}</li>", esc(&bullet));
            }
            let _ = writeln!(experience, "</ul>");
        }
        let _ = writeln!(experience, "</article>");
    }
    if !experience.is_empty() {
        open_section(
            &mut out,
            section_title(&doc.headings.experience, "Experience"),
        );
        let _ = write!(out, "{experience}");
        close_section(&mut out);
    }

    // Earlier work
    let mut earlier = String::new();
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
            let _ = writeln!(earlier, "<li>{}</li>", esc(&line));
        }
    }
    if !earlier.is_empty() {
        open_section(
            &mut out,
            section_title(&doc.headings.earlier_work, "Earlier Work"),
        );
        let _ = writeln!(out, "<ul>{earlier}</ul>");
        close_section(&mut out);
    }

    // Projects
    let mut projects = String::new();
    for project in &doc.projects {
        let name = clean(&project.name);
        let url = clean(&project.url);
        let header = match (name.is_empty(), url.is_empty()) {
            (false, true) => name,
            (false, false) => format!("{name} ({url})"),
            (true, false) => url,
            (true, true) => String::new(),
        };
        let summary = clean(&project.summary);
        let tech: Vec<String> = project
            .tech
            .iter()
            .map(|t| clean(t))
            .filter(|t| !t.is_empty())
            .collect();
        let highlights: Vec<String> = project
            .highlights
            .iter()
            .map(|h| clean(h))
            .filter(|h| !h.is_empty())
            .collect();
        if header.is_empty() && summary.is_empty() && tech.is_empty() && highlights.is_empty() {
            continue;
        }
        let _ = writeln!(projects, "<article class=\"entry\">");
        if !header.is_empty() {
            let _ = writeln!(projects, "<h3>{}</h3>", esc(&header));
        }
        if !summary.is_empty() {
            let _ = writeln!(projects, "<p>{}</p>", esc(&summary));
        }
        if !tech.is_empty() {
            let _ = writeln!(
                projects,
                "<p><strong>Tech:</strong> {}</p>",
                esc(&tech.join(", "))
            );
        }
        if !highlights.is_empty() {
            let _ = writeln!(projects, "<ul>");
            for highlight in highlights {
                let _ = writeln!(projects, "<li>{}</li>", esc(&highlight));
            }
            let _ = writeln!(projects, "</ul>");
        }
        let _ = writeln!(projects, "</article>");
    }
    if !projects.is_empty() {
        open_section(&mut out, section_title(&doc.headings.projects, "Projects"));
        let _ = write!(out, "{projects}");
        close_section(&mut out);
    }

    // Education
    let mut education = String::new();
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
            let _ = writeln!(education, "<li>{}</li>", esc(&line));
        }
    }
    if !education.is_empty() {
        open_section(
            &mut out,
            section_title(&doc.headings.education, "Education"),
        );
        let _ = writeln!(out, "<ul>{education}</ul>");
        close_section(&mut out);
    }

    // Certifications
    let mut certifications = String::new();
    for cert in &doc.certifications {
        let cert_name = clean(&cert.name);
        let issuer = clean(&cert.issuer);
        let date = clean(&cert.date);
        let url = clean(&cert.url);
        let mut line = match (cert_name.is_empty(), issuer.is_empty()) {
            (true, true) => String::new(),
            (false, true) => cert_name,
            (true, false) => issuer,
            (false, false) => format!("{cert_name} — {issuer}"),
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
            let _ = writeln!(certifications, "<li>{}</li>", esc(&line));
        }
    }
    if !certifications.is_empty() {
        open_section(
            &mut out,
            section_title(&doc.headings.certifications, "Certifications"),
        );
        let _ = writeln!(out, "<ul>{certifications}</ul>");
        close_section(&mut out);
    }

    // Custom sections
    for section in &doc.custom_sections {
        let items: Vec<String> = section
            .items
            .iter()
            .map(|i| clean(i))
            .filter(|i| !i.is_empty())
            .collect();
        if items.is_empty() {
            continue;
        }
        let title = clean(&section.title);
        let title = if title.is_empty() {
            "Additional".to_string()
        } else {
            title
        };
        open_section(&mut out, &title);
        let _ = writeln!(out, "<ul>");
        for item in items {
            let _ = writeln!(out, "<li>{}</li>", esc(&item));
        }
        let _ = writeln!(out, "</ul>");
        close_section(&mut out);
    }

    let _ = writeln!(out, "</main>");
    let _ = writeln!(out, "</body>");
    let _ = writeln!(out, "</html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn sample() -> ResumeDocument {
        let mut doc = ResumeDocument::new("Alex Rivera");
        doc.basics.name = "Alex Rivera".into();
        doc.basics.headline = "Web Developer & Instructor".into();
        doc.basics.email = "alex@example.com".into();
        doc.summary = "Builds <b>safe</b> pages.\n\nSecond paragraph.".into();
        doc.skills.push(SkillGroup {
            name: "Web".into(),
            keywords: vec!["HTML".into(), "CSS".into()],
        });
        doc.experience.push(ExperienceEntry {
            id: "e1".into(),
            company: "Example \"Works\"".into(),
            role: "Developer".into(),
            start: "2020".into(),
            is_current: true,
            bullets: vec!["Wrote <script>alert('x')</script> tests.".into()],
            ..Default::default()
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
    fn self_contained_html_escapes_user_text() {
        let html = render(&sample());
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<title>Alex Rivera — Resume</title>"));
        assert!(html.contains("<meta name=\"author\" content=\"Alex Rivera\">"));
        assert!(html.contains("<h1>Alex Rivera</h1>"));
        assert!(html.contains("Web Developer &amp; Instructor"));
        assert!(html.contains("Builds &lt;b&gt;safe&lt;/b&gt; pages."));
        assert!(html.contains("<p>Second paragraph.</p>"));
        assert!(html.contains("Example &quot;Works&quot;"));
        assert!(html.contains("Wrote &lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; tests."));
        assert!(!html.contains("<script"));
        assert!(!html.contains("<link"));
        assert!(!html.contains("<img"));
        assert!(!html.contains("src=\"http"));
        assert!(!html.contains("ResumeHydra"));
    }

    #[test]
    fn empty_document_is_still_valid_html() {
        let html = render(&ResumeDocument::default());
        assert!(html.contains("<!doctype html>"));
        assert!(html.contains("<title>Resume</title>"));
        assert!(html.contains("<main class=\"resume\">"));
        assert!(!html.contains("<header>"));
        assert!(!html.contains("<section>"));
    }
}
