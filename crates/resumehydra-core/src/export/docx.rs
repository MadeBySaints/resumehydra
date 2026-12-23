//! DOCX export: a small, valid Office Open XML document built in memory.
//! Single column, real headings and list paragraphs, no text boxes.
//! Document properties carry only the name in the resume (or nothing).

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::ExportError;
use crate::model::{Basics, ResumeDocument};

pub fn render(doc: &ResumeDocument) -> Result<Vec<u8>, ExportError> {
    let files: [(&str, String); 7] = [
        ("[Content_Types].xml", content_types().to_string()),
        ("_rels/.rels", root_rels().to_string()),
        ("word/document.xml", build_document(doc)),
        ("word/styles.xml", styles().to_string()),
        ("word/numbering.xml", numbering().to_string()),
        ("word/_rels/document.xml.rels", document_rels().to_string()),
        ("docProps/core.xml", core_props(doc)),
    ];

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, content) in files {
            zip.start_file(name, options)
                .map_err(|e| ExportError(format!("could not build the DOCX file: {e}")))?;
            zip.write_all(content.as_bytes())
                .map_err(|e| ExportError(format!("could not build the DOCX file: {e}")))?;
        }
        zip.finish()
            .map_err(|e| ExportError(format!("could not build the DOCX file: {e}")))?;
    }
    Ok(cursor.into_inner())
}

// ---------------------------------------------------------------------------
// Shared text helpers. Also used by the import tests.
// ---------------------------------------------------------------------------

/// Text for a date range, for example "2017 to present" or "2019 to 2022".
pub(crate) fn date_range(start: &str, end: &str, is_current: bool) -> String {
    let start = start.trim();
    let end = end.trim();
    if !start.is_empty() && !end.is_empty() {
        format!("{start} to {end}")
    } else if !start.is_empty() {
        if is_current {
            format!("{start} to present")
        } else {
            start.to_string()
        }
    } else if !end.is_empty() {
        end.to_string()
    } else if is_current {
        "present".to_string()
    } else {
        String::new()
    }
}

/// Join non-empty pieces with ", ".
pub(crate) fn join_comma(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The contact line printed under the headline.
pub(crate) fn contact_line(basics: &Basics) -> String {
    let mut parts: Vec<String> = Vec::new();
    for value in [
        &basics.location,
        &basics.phone,
        &basics.email,
        &basics.website,
    ] {
        let value = value.trim();
        if !value.is_empty() {
            parts.push(value.to_string());
        }
    }
    for profile in &basics.profiles {
        let url = profile.url.trim();
        let username = profile.username.trim();
        let network = profile.network.trim();
        let value = if !url.is_empty() {
            url.to_string()
        } else if !username.is_empty() {
            if network.is_empty() {
                username.to_string()
            } else {
                format!("{network}: {username}")
            }
        } else {
            String::new()
        };
        if !value.is_empty() {
            parts.push(value);
        }
    }
    parts.join(" | ")
}

pub(crate) fn job_heading(role: &str, company: &str, location: &str) -> String {
    join_comma(&[role, company, location])
}

pub(crate) fn earlier_line(role: &str, company: &str, dates: &str) -> String {
    let base = join_comma(&[role, company]);
    let dates = dates.trim();
    if dates.is_empty() {
        base
    } else if base.is_empty() {
        dates.to_string()
    } else {
        format!("{base}, {dates}")
    }
}

pub(crate) fn education_line(entry: &crate::model::EducationEntry) -> String {
    let base = join_comma(&[&entry.degree, &entry.institution]);
    let dates = date_range(&entry.start, &entry.end, false);
    if dates.is_empty() {
        base
    } else if base.is_empty() {
        dates
    } else {
        format!("{base}, {dates}")
    }
}

/// Escape text for XML and drop characters that are not allowed in XML 1.0.
pub(crate) fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// WordprocessingML building blocks
// ---------------------------------------------------------------------------

fn text_run(text: &str, bold: bool, italic: bool) -> String {
    let mut props = String::new();
    if bold {
        props.push_str("<w:b/><w:bCs/>");
    }
    if italic {
        props.push_str("<w:i/><w:iCs/>");
    }
    let props = if props.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{props}</w:rPr>")
    };
    format!(
        "<w:r>{props}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_escape(text)
    )
}

fn paragraph(style: Option<&str>, bullet: bool, runs: &str) -> String {
    let mut ppr = String::new();
    if style.is_some() || bullet {
        ppr.push_str("<w:pPr>");
        if let Some(style) = style {
            ppr.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
        }
        if bullet {
            ppr.push_str("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>");
        }
        ppr.push_str("</w:pPr>");
    }
    format!("<w:p>{ppr}{runs}</w:p>")
}

fn heading_text(title: &str) -> String {
    paragraph(Some("Heading1"), false, &text_run(title, false, false))
}

fn bullet_paragraph(runs: &str) -> String {
    paragraph(Some("ListParagraph"), true, runs)
}

fn build_document(doc: &ResumeDocument) -> String {
    let mut body = String::new();

    if !doc.basics.name.trim().is_empty() {
        body.push_str(&paragraph(
            Some("Title"),
            false,
            &text_run(doc.basics.name.trim(), false, false),
        ));
    }
    if !doc.basics.headline.trim().is_empty() {
        body.push_str(&paragraph(
            None,
            false,
            &text_run(doc.basics.headline.trim(), false, false),
        ));
    }
    let contact = contact_line(&doc.basics);
    if !contact.is_empty() {
        body.push_str(&paragraph(None, false, &text_run(&contact, false, false)));
    }

    // Summary
    if !doc.summary.trim().is_empty() {
        body.push_str(&heading_text(&doc.headings.summary));
        body.push_str(&paragraph(
            None,
            false,
            &text_run(doc.summary.trim(), false, false),
        ));
    }

    // Skills
    let mut skill_bullets = String::new();
    for group in &doc.skills {
        let name = group.name.trim();
        let keywords: Vec<&str> = group
            .keywords
            .iter()
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .collect();
        if name.is_empty() && keywords.is_empty() {
            continue;
        }
        let mut runs = String::new();
        if !name.is_empty() {
            runs.push_str(&text_run(&format!("{name}:"), true, false));
            if !keywords.is_empty() {
                runs.push_str(&text_run(&format!(" {}", keywords.join(", ")), false, false));
            }
        } else {
            runs.push_str(&text_run(&keywords.join(", "), false, false));
        }
        skill_bullets.push_str(&bullet_paragraph(&runs));
    }
    if !skill_bullets.is_empty() {
        body.push_str(&heading_text(&doc.headings.skills));
        body.push_str(&skill_bullets);
    }

    // Experience
    let mut experience_xml = String::new();
    for entry in &doc.experience {
        let title = job_heading(&entry.role, &entry.company, &entry.location);
        let dates = date_range(&entry.start, &entry.end, entry.is_current);
        let has_bullets = entry.bullets.iter().any(|b| !b.trim().is_empty());
        if title.is_empty()
            && dates.is_empty()
            && entry.summary.trim().is_empty()
            && !has_bullets
        {
            continue;
        }
        if !title.is_empty() {
            experience_xml.push_str(&paragraph(
                Some("Heading2"),
                false,
                &text_run(&title, false, false),
            ));
        }
        if !dates.is_empty() {
            experience_xml.push_str(&paragraph(None, false, &text_run(&dates, false, true)));
        }
        if !entry.summary.trim().is_empty() {
            experience_xml.push_str(&paragraph(
                None,
                false,
                &text_run(entry.summary.trim(), false, false),
            ));
        }
        for bullet in &entry.bullets {
            let text = bullet.trim();
            if !text.is_empty() {
                experience_xml.push_str(&bullet_paragraph(&text_run(text, false, false)));
            }
        }
    }
    if !experience_xml.is_empty() {
        body.push_str(&heading_text(&doc.headings.experience));
        body.push_str(&experience_xml);
    }

    // Earlier work
    let mut earlier_xml = String::new();
    for entry in &doc.earlier_work {
        let line = earlier_line(&entry.role, &entry.company, &entry.dates);
        if !line.is_empty() {
            earlier_xml.push_str(&paragraph(None, false, &text_run(&line, false, false)));
        }
    }
    if !earlier_xml.is_empty() {
        body.push_str(&heading_text(&doc.headings.earlier_work));
        body.push_str(&earlier_xml);
    }

    // Projects
    let mut projects_xml = String::new();
    for project in &doc.projects {
        let name = project.name.trim();
        let summary = project.summary.trim();
        let tech: Vec<&str> = project
            .tech
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        let url = project.url.trim();
        let has_highlights = project.highlights.iter().any(|h| !h.trim().is_empty());
        if name.is_empty() && summary.is_empty() && tech.is_empty() && url.is_empty() && !has_highlights
        {
            continue;
        }
        if !name.is_empty() {
            projects_xml.push_str(&paragraph(
                Some("Heading2"),
                false,
                &text_run(name, false, false),
            ));
        }
        if !summary.is_empty() {
            projects_xml.push_str(&paragraph(None, false, &text_run(summary, false, false)));
        }
        if !url.is_empty() {
            projects_xml.push_str(&paragraph(None, false, &text_run(url, false, false)));
        }
        if !tech.is_empty() {
            projects_xml.push_str(&paragraph(
                None,
                false,
                &text_run(&format!("Tech: {}", tech.join(", ")), false, false),
            ));
        }
        for highlight in &project.highlights {
            let text = highlight.trim();
            if !text.is_empty() {
                projects_xml.push_str(&bullet_paragraph(&text_run(text, false, false)));
            }
        }
    }
    if !projects_xml.is_empty() {
        body.push_str(&heading_text(&doc.headings.projects));
        body.push_str(&projects_xml);
    }

    // Education
    let mut education_xml = String::new();
    for entry in &doc.education {
        let line = education_line(entry);
        if !line.is_empty() {
            education_xml.push_str(&paragraph(None, false, &text_run(&line, false, false)));
        }
        if !entry.details.trim().is_empty() {
            education_xml.push_str(&paragraph(
                None,
                false,
                &text_run(entry.details.trim(), false, false),
            ));
        }
    }
    if !education_xml.is_empty() {
        body.push_str(&heading_text(&doc.headings.education));
        body.push_str(&education_xml);
    }

    // Certifications
    let mut certifications_xml = String::new();
    for cert in &doc.certifications {
        let line = join_comma(&[&cert.name, &cert.issuer, &cert.date, &cert.url]);
        if !line.is_empty() {
            certifications_xml.push_str(&paragraph(None, false, &text_run(&line, false, false)));
        }
    }
    if !certifications_xml.is_empty() {
        body.push_str(&heading_text(&doc.headings.certifications));
        body.push_str(&certifications_xml);
    }

    // Custom sections
    for section in &doc.custom_sections {
        let items: Vec<&str> = section
            .items
            .iter()
            .map(|i| i.trim())
            .filter(|i| !i.is_empty())
            .collect();
        let title = section.title.trim();
        if title.is_empty() && items.is_empty() {
            continue;
        }
        if !title.is_empty() {
            body.push_str(&heading_text(title));
        }
        for item in items {
            body.push_str(&bullet_paragraph(&text_run(item, false, false)));
        }
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"{W_NS}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"864\" w:right=\"1008\" w:bottom=\"864\" w:left=\"1008\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>\n"
    )
}

// ---------------------------------------------------------------------------
// Static package parts
// ---------------------------------------------------------------------------

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn content_types() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
</Types>\n"
}

fn root_rels() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
</Relationships>\n"
}

fn document_rels() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
</Relationships>\n"
}

fn numbering() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\
<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"&#xF0B7;\"/><w:lvlJc w:val=\"left\"/>\
<w:pPr><w:ind w:left=\"360\" w:hanging=\"360\"/></w:pPr>\
<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/></w:rPr></w:lvl>\
</w:abstractNum>\
<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
</w:numbering>\n"
}

fn styles() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults>\
<w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault>\
<w:pPrDefault><w:pPr><w:spacing w:after=\"40\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
</w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:after=\"40\"/></w:pPr>\
<w:rPr><w:b/><w:bCs/><w:color w:val=\"2E2255\"/><w:sz w:val=\"44\"/><w:szCs w:val=\"44\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:spacing w:before=\"200\" w:after=\"60\"/><w:outlineLvl w:val=\"0\"/></w:pPr>\
<w:rPr><w:b/><w:bCs/><w:color w:val=\"2E2255\"/><w:sz w:val=\"25\"/><w:szCs w:val=\"25\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:spacing w:before=\"120\" w:after=\"20\"/><w:outlineLvl w:val=\"1\"/></w:pPr>\
<w:rPr><w:b/><w:bCs/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:ind w:left=\"360\" w:hanging=\"360\"/></w:pPr></w:style>\
</w:styles>\n"
}

fn core_props(doc: &ResumeDocument) -> String {
    let name = doc.basics.name.trim();
    let title = {
        let t = doc.title.trim();
        if !t.is_empty() {
            t
        } else if !name.is_empty() {
            name
        } else {
            "Resume"
        }
    };
    let creator = if name.is_empty() {
        String::new()
    } else {
        format!("<dc:creator>{}</dc:creator>", xml_escape(name))
    };
    let last_modified = if name.is_empty() {
        String::new()
    } else {
        format!("<cp:lastModifiedBy>{}</cp:lastModifiedBy>", xml_escape(name))
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
<dc:title>{}</dc:title>{creator}{last_modified}</cp:coreProperties>\n",
        xml_escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use std::io::Read;

    fn sample_doc() -> ResumeDocument {
        let mut doc = ResumeDocument::new("Alex Sample - Master");
        doc.basics = Basics {
            name: "Alex Sample".into(),
            headline: "Software Engineer | Test Builder".into(),
            email: "alex@example.com".into(),
            phone: "+1 555 0100".into(),
            location: "Sampletown, PA 18000".into(),
            website: "example.com".into(),
            profiles: vec![Profile {
                network: "GitHub".into(),
                username: "alexsample".into(),
                url: "github.com/alexsample".into(),
            }],
        };
        doc.headings.skills = "Technical Skills".into();
        doc.summary = "Builds small, reliable tools & tests them.".into();
        doc.skills = vec![
            SkillGroup {
                name: "Languages".into(),
                keywords: vec!["Rust".into(), "TypeScript".into(), "Go".into()],
            },
            SkillGroup {
                name: "Infrastructure".into(),
                keywords: vec!["Linux".into(), "Docker Compose".into()],
            },
        ];
        doc.experience = vec![
            ExperienceEntry {
                id: "exp-1".into(),
                company: "Sample Works".into(),
                role: "Independent Developer".into(),
                location: String::new(),
                start: "2021".into(),
                end: "present".into(),
                is_current: true,
                summary: "Builds sample products.".into(),
                bullets: vec![
                    "Made a demo app <with> & symbols.".into(),
                    "Wrote tests for every export.".into(),
                ],
            },
            ExperienceEntry {
                id: "exp-2".into(),
                company: "Example Corp".into(),
                role: "Field Lead".into(),
                location: "Sampletown, PA".into(),
                start: "March 2018".into(),
                end: "May 2020".into(),
                is_current: false,
                summary: String::new(),
                bullets: vec!["Led a crew of five.".into()],
            },
        ];
        doc.earlier_work = vec![EarlierRole {
            role: "Groundskeeper".into(),
            company: "Sample Club".into(),
            dates: "2015 to 2018".into(),
        }];
        doc.projects = vec![ProjectEntry {
            id: "proj-1".into(),
            name: "SampleTool".into(),
            summary: "A small sample tool.".into(),
            highlights: vec!["Exports documents.".into()],
            tech: vec!["Rust".into(), "WASM".into()],
            url: "example.com/sampletool".into(),
        }];
        doc.education = vec![EducationEntry {
            id: "edu-1".into(),
            institution: "Sample Valley High School".into(),
            degree: "High school diploma".into(),
            end: "2014".into(),
            ..Default::default()
        }];
        doc.certifications = vec![Certification {
            name: "Sample Certificate".into(),
            issuer: "Sample Institute".into(),
            date: "2022".into(),
            url: String::new(),
        }];
        doc.custom_sections = vec![CustomSection {
            id: "custom-1".into(),
            title: "Volunteering".into(),
            items: vec!["Mentors new builders.".into()],
        }];
        doc
    }

    #[test]
    fn export_produces_a_readable_zip_with_all_parts() {
        let bytes = render(&sample_doc()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/styles.xml",
            "word/numbering.xml",
            "word/_rels/document.xml.rels",
            "docProps/core.xml",
        ] {
            assert!(archive.by_name(part).is_ok(), "missing {part}");
        }
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        roxmltree::Document::parse(&document).expect("document.xml must be valid XML");
        assert!(document.contains("Alex Sample"));
        assert!(document.contains("&lt;with&gt; &amp; symbols"));
        assert!(document.contains("w:numPr"));
        assert!(document.contains("Heading1"));
        assert!(document.contains("Heading2"));
        assert!(document.contains("Technical Skills"));
        assert!(document.contains("Groundskeeper"));
        assert!(document.contains("Volunteering"));
    }

    #[test]
    fn document_properties_carry_only_the_name_and_title() {
        let bytes = render(&sample_doc()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut core = String::new();
        archive
            .by_name("docProps/core.xml")
            .unwrap()
            .read_to_string(&mut core)
            .unwrap();
        assert!(core.contains("<dc:creator>Alex Sample</dc:creator>"));
        assert!(core.contains("<dc:title>Alex Sample - Master</dc:title>"));
        assert!(!core.contains("ResumeHydra"));
        assert!(!core.to_ascii_lowercase().contains("libreoffice"));
    }

    #[test]
    fn empty_document_still_exports_valid_docx() {
        let doc = ResumeDocument::new("Empty");
        let bytes = render(&doc).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        roxmltree::Document::parse(&document).unwrap();
        assert!(document.contains("<w:sectPr>"));
        // No personal data leaks into an empty document.
        let mut core = String::new();
        archive
            .by_name("docProps/core.xml")
            .unwrap()
            .read_to_string(&mut core)
            .unwrap();
        assert!(!core.contains("<dc:creator>"));
    }
}
