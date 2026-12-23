//! PDF export: a small PDF writer with no external dependencies.
//!
//! The output is a single-column, US Letter PDF with a real text layer
//! (standard Helvetica fonts, WinAnsi encoding, no images or hidden text),
//! wrapped by measured character widths and split across pages as needed.

use super::docx::{contact_line, date_range, earlier_line, education_line, join_comma, job_heading};
use super::ExportError;
use crate::model::ResumeDocument;

const PAGE_W: f32 = 612.0;
const PAGE_H: f32 = 792.0;
const MARGIN: f32 = 46.8; // 0.65 inch
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;
const HEADING_COLOR: [f32; 3] = [0.180, 0.133, 0.333];

const NAME_SIZE: f32 = 20.0;
const HEADLINE_SIZE: f32 = 10.5;
const CONTACT_SIZE: f32 = 9.5;
const SECTION_SIZE: f32 = 11.5;
const JOB_SIZE: f32 = 10.5;
const DATES_SIZE: f32 = 9.5;
const BODY_SIZE: f32 = 10.0;

/// Render a resume document as PDF bytes.
pub fn render(doc: &ResumeDocument) -> Result<Vec<u8>, ExportError> {
    let layout = compose(doc);
    let page_count = layout.pages.len();
    let page_ids: Vec<usize> = (0..page_count).map(|index| 7 + index * 2).collect();
    let kids = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");

    let mut objects: Vec<Vec<u8>> = Vec::with_capacity(6 + page_count * 2);
    // 1: catalog
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    // 2: page tree
    objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());
    // 3, 4, 5: fonts
    for base_font in ["Helvetica", "Helvetica-Bold", "Helvetica-Oblique"] {
        objects.push(
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding /WinAnsiEncoding >>"
            )
            .into_bytes(),
        );
    }
    // 6: document information
    objects.push(info_object(doc).into_bytes());
    // Pages and their content streams.
    for (index, ops) in layout.pages.iter().enumerate() {
        let content_id = 7 + index * 2 + 1;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {content_id} 0 R >>"
            )
            .into_bytes(),
        );
        let content: &[u8] = if ops.is_empty() { b"\n" } else { ops.as_bytes() };
        let mut stream = Vec::with_capacity(content.len() + 40);
        stream.extend_from_slice(format!("<< /Length {} >>\nstream\n", content.len()).as_bytes());
        stream.extend_from_slice(content);
        stream.extend_from_slice(b"\nendstream");
        objects.push(stream);
    }

    let mut out: Vec<u8> = Vec::new();
    // ASCII-only output: offsets in the text form match byte offsets.
    out.extend_from_slice(b"%PDF-1.4\n%ResumeHydra\n");
    let mut offsets: Vec<usize> = vec![0; objects.len()];
    for (index, object) in objects.iter().enumerate() {
        offsets[index] = out.len();
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_at = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

/// Number of pages this resume takes in the exported PDF. The app shows it in
/// the length guide. It never limits or trims the resume.
pub fn page_count(doc: &ResumeDocument) -> usize {
    compose(doc).pages.len()
}

fn info_object(doc: &ResumeDocument) -> String {
    let name = doc.basics.name.trim();
    let title = if !doc.title.trim().is_empty() {
        doc.title.trim()
    } else if !name.is_empty() {
        name
    } else {
        "Resume"
    };
    let author = if name.is_empty() {
        String::new()
    } else {
        format!(" /Author ({})", encode_pdf_string(name))
    };
    format!(
        "<< /Title ({}){author} /Creator (ResumeHydra) /Producer (ResumeHydra) >>",
        encode_pdf_string(title)
    )
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Font {
    Regular,
    Bold,
    Oblique,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
            Font::Oblique => "F3",
        }
    }

    fn widths(self) -> &'static [u16; 95] {
        match self {
            Font::Bold => &HELVETICA_BOLD_WIDTHS,
            _ => &HELVETICA_WIDTHS,
        }
    }
}

struct Layout {
    pages: Vec<String>,
    y: f32,
}

impl Layout {
    fn new() -> Self {
        Self {
            pages: vec![String::new()],
            y: PAGE_H - MARGIN,
        }
    }

    fn page_is_empty(&self) -> bool {
        self.pages.last().map(|page| page.is_empty()).unwrap_or(true)
    }

    fn new_page(&mut self) {
        self.pages.push(String::new());
        self.y = PAGE_H - MARGIN;
    }

    fn ensure(&mut self, height: f32) {
        if self.y - height < MARGIN && !self.page_is_empty() {
            self.new_page();
        }
    }

    fn space(&mut self, amount: f32) {
        self.y -= amount;
    }

    fn text_at(
        &mut self,
        x: f32,
        top: f32,
        font: Font,
        size: f32,
        text: &str,
        color: Option<[f32; 3]>,
    ) {
        let baseline = top - size * 0.85;
        let encoded = encode_pdf_string(text);
        let page = self.pages.last_mut().unwrap();
        if let Some([r, g, b]) = color {
            page.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\n"));
        }
        page.push_str(&format!(
            "BT /{} {} Tf 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
            font.resource(),
            number(size),
            x,
            baseline,
            encoded
        ));
        if color.is_some() {
            page.push_str("0 0 0 rg\n");
        }
    }

    fn line(&mut self, x: f32, font: Font, size: f32, text: &str, color: Option<[f32; 3]>) {
        let leading = size * 1.32;
        self.ensure(leading);
        let top = self.y;
        self.text_at(x, top, font, size, text, color);
        self.y -= leading;
    }

    fn paragraph(
        &mut self,
        x: f32,
        max_width: f32,
        font: Font,
        size: f32,
        text: &str,
        color: Option<[f32; 3]>,
    ) {
        for line in wrap_text(text, font, size, max_width) {
            self.line(x, font, size, &line, color);
        }
    }

    fn bullet(&mut self, text: &str) {
        let size = BODY_SIZE;
        let leading = size * 1.32;
        let indent = 16.0;
        let lines = wrap_text(text, Font::Regular, size, CONTENT_W - indent);
        for (index, line) in lines.iter().enumerate() {
            self.ensure(leading);
            let top = self.y;
            if index == 0 {
                self.text_at(MARGIN + 3.0, top, Font::Regular, size, "\u{2022}", None);
            }
            self.text_at(MARGIN + indent, top, Font::Regular, size, line, None);
            self.y -= leading;
        }
    }
}

fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn section_heading(layout: &mut Layout, title: &str) {
    let title = title.trim();
    if title.is_empty() {
        return;
    }
    layout.space(8.0);
    layout.line(
        MARGIN,
        Font::Bold,
        SECTION_SIZE,
        title,
        Some(HEADING_COLOR),
    );
    layout.space(1.0);
}

fn compose(doc: &ResumeDocument) -> Layout {
    let mut layout = Layout::new();

    // Header block.
    let name = doc.basics.name.trim();
    if !name.is_empty() {
        layout.line(MARGIN, Font::Bold, NAME_SIZE, name, Some(HEADING_COLOR));
    }
    let headline = doc.basics.headline.trim();
    if !headline.is_empty() {
        layout.line(MARGIN, Font::Regular, HEADLINE_SIZE, headline, None);
    }
    let contact = contact_line(&doc.basics);
    if !contact.is_empty() {
        layout.paragraph(MARGIN, CONTENT_W, Font::Regular, CONTACT_SIZE, &contact, None);
    }
    layout.space(6.0);

    // Summary.
    if !doc.summary.trim().is_empty() {
        section_heading(&mut layout, &doc.headings.summary);
        layout.paragraph(
            MARGIN,
            CONTENT_W,
            Font::Regular,
            BODY_SIZE,
            doc.summary.trim(),
            None,
        );
    }

    // Skills.
    let mut wrote_heading = false;
    for group in &doc.skills {
        let group_name = group.name.trim();
        let keywords: Vec<&str> = group
            .keywords
            .iter()
            .map(|keyword| keyword.trim())
            .filter(|keyword| !keyword.is_empty())
            .collect();
        if group_name.is_empty() && keywords.is_empty() {
            continue;
        }
        if !wrote_heading {
            section_heading(&mut layout, &doc.headings.skills);
            wrote_heading = true;
        }
        let line = if group_name.is_empty() {
            keywords.join(", ")
        } else if keywords.is_empty() {
            format!("{group_name}:")
        } else {
            format!("{group_name}: {}", keywords.join(", "))
        };
        layout.bullet(&line);
    }

    // Experience.
    let mut wrote_heading = false;
    for entry in &doc.experience {
        let title = job_heading(&entry.role, &entry.company, &entry.location);
        let dates = date_range(&entry.start, &entry.end, entry.is_current);
        let has_bullets = entry.bullets.iter().any(|bullet| !bullet.trim().is_empty());
        if title.is_empty() && dates.is_empty() && entry.summary.trim().is_empty() && !has_bullets {
            continue;
        }
        if !wrote_heading {
            section_heading(&mut layout, &doc.headings.experience);
            wrote_heading = true;
        } else {
            layout.space(4.0);
        }
        if !title.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Bold, JOB_SIZE, &title, None);
        }
        if !dates.is_empty() {
            layout.line(MARGIN, Font::Oblique, DATES_SIZE, &dates, None);
        }
        if !entry.summary.trim().is_empty() {
            layout.paragraph(
                MARGIN,
                CONTENT_W,
                Font::Regular,
                BODY_SIZE,
                entry.summary.trim(),
                None,
            );
        }
        for bullet in &entry.bullets {
            let text = bullet.trim();
            if !text.is_empty() {
                layout.bullet(text);
            }
        }
    }

    // Earlier work.
    let earlier: Vec<String> = doc
        .earlier_work
        .iter()
        .map(|entry| earlier_line(&entry.role, &entry.company, &entry.dates))
        .filter(|line| !line.is_empty())
        .collect();
    if !earlier.is_empty() {
        section_heading(&mut layout, &doc.headings.earlier_work);
        for line in &earlier {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, line, None);
        }
    }

    // Projects.
    let mut wrote_heading = false;
    for project in &doc.projects {
        let project_name = project.name.trim();
        let summary = project.summary.trim();
        let url = project.url.trim();
        let tech: Vec<&str> = project
            .tech
            .iter()
            .map(|item| item.trim())
            .filter(|item| !item.is_empty())
            .collect();
        let has_highlights = project
            .highlights
            .iter()
            .any(|highlight| !highlight.trim().is_empty());
        if project_name.is_empty()
            && summary.is_empty()
            && url.is_empty()
            && tech.is_empty()
            && !has_highlights
        {
            continue;
        }
        if !wrote_heading {
            section_heading(&mut layout, &doc.headings.projects);
            wrote_heading = true;
        } else {
            layout.space(4.0);
        }
        if !project_name.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Bold, JOB_SIZE, project_name, None);
        }
        if !summary.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, summary, None);
        }
        if !url.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, url, None);
        }
        if !tech.is_empty() {
            layout.paragraph(
                MARGIN,
                CONTENT_W,
                Font::Regular,
                BODY_SIZE,
                &format!("Tech: {}", tech.join(", ")),
                None,
            );
        }
        for highlight in &project.highlights {
            let text = highlight.trim();
            if !text.is_empty() {
                layout.bullet(text);
            }
        }
    }

    // Education.
    let mut wrote_heading = false;
    for entry in &doc.education {
        let line = education_line(entry);
        let details = entry.details.trim();
        if line.is_empty() && details.is_empty() {
            continue;
        }
        if !wrote_heading {
            section_heading(&mut layout, &doc.headings.education);
            wrote_heading = true;
        }
        if !line.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, &line, None);
        }
        if !details.is_empty() {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, details, None);
        }
    }

    // Certifications.
    let certificates: Vec<String> = doc
        .certifications
        .iter()
        .map(|cert| join_comma(&[&cert.name, &cert.issuer, &cert.date, &cert.url]))
        .filter(|line| !line.is_empty())
        .collect();
    if !certificates.is_empty() {
        section_heading(&mut layout, &doc.headings.certifications);
        for line in &certificates {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, line, None);
        }
    }

    // Custom sections.
    for section in &doc.custom_sections {
        let title = section.title.trim();
        let items: Vec<&str> = section
            .items
            .iter()
            .map(|item| item.trim())
            .filter(|item| !item.is_empty())
            .collect();
        if title.is_empty() && items.is_empty() {
            continue;
        }
        section_heading(&mut layout, title);
        for item in items {
            layout.bullet(item);
        }
    }

    layout
}

// ---------------------------------------------------------------------------
// Text measuring and wrapping
// ---------------------------------------------------------------------------

// Helvetica advance widths (units per 1000 em) for ASCII 32..=126.
const HELVETICA_WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // 32..=47
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 48..=57
    278, 278, 584, 584, 584, 556, 1015, // 58..=64
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667,
    611, 722, 667, 944, 667, 667, 611, // 65..=90
    278, 278, 278, 469, 556, 333, // 91..=96
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, // 97..=122
    334, 260, 334, 584, // 123..=126
];

// Helvetica-Bold advance widths (units per 1000 em) for ASCII 32..=126.
const HELVETICA_BOLD_WIDTHS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, // 32..=47
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 48..=57
    333, 333, 584, 584, 584, 611, 975, // 58..=64
    722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667,
    611, 722, 667, 944, 667, 667, 611, // 65..=90
    333, 278, 333, 584, 556, 333, // 91..=96
    556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556,
    333, 611, 556, 778, 556, 556, 500, // 97..=122
    389, 280, 389, 584, // 123..=126
];

/// Map a Unicode character to its WinAnsi code. Unsupported characters become
/// '?' (the layout stays valid; no hidden data is added).
fn winansi_byte(ch: char) -> u8 {
    match ch {
        ' '..='~' => ch as u8,
        '\u{00A0}'..='\u{00FF}' => ch as u8,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201C}' => 0x93,
        '\u{201D}' => 0x94,
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{2026}' => 0x85,
        '\u{20AC}' => 0x80,
        '\u{2122}' => 0x99,
        '\u{0160}' => 0x8A,
        '\u{0161}' => 0x9A,
        '\u{017D}' => 0x8E,
        '\u{017E}' => 0x9E,
        '\u{0152}' => 0x8C,
        '\u{0153}' => 0x9C,
        '\u{0178}' => 0x9F,
        '\t' | '\n' | '\r' => b' ',
        _ => b'?',
    }
}

/// Encode text for a PDF literal string: only spaces, visible ASCII and octal
/// escapes for WinAnsi bytes above 126 appear in the output.
fn encode_pdf_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let byte = winansi_byte(ch);
        match byte {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            32..=126 => out.push(byte as char),
            _ => out.push_str(&format!("\\{byte:03o}")),
        }
    }
    out
}

fn char_width_units(byte: u8, font: Font) -> f32 {
    match byte {
        32..=126 => font.widths()[(byte - 32) as usize] as f32,
        0x95 => 350.0,             // bullet
        0x96 | 0x97 | 0x85 => 1000.0, // dashes and ellipsis
        0xA0 => 278.0,             // non-breaking space
        _ => 556.0,
    }
}

fn text_width(text: &str, font: Font, size: f32) -> f32 {
    let units: f32 = text
        .chars()
        .map(|ch| char_width_units(winansi_byte(ch), font))
        .sum();
    units * size / 1000.0
}

fn wrap_text(text: &str, font: Font, size: f32, max_width: f32) -> Vec<String> {
    let a = max_width.max(20.0);
    let max_width = a;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        // Break a word that is wider than the line into pieces.
        let mut pieces: Vec<String> = Vec::new();
        if text_width(word, font, size) > max_width {
            let mut chunk = String::new();
            for ch in word.chars() {
                let mut test = chunk.clone();
                test.push(ch);
                if text_width(&test, font, size) > max_width && !chunk.is_empty() {
                    pieces.push(std::mem::take(&mut chunk));
                }
                chunk.push(ch);
            }
            if !chunk.is_empty() {
                pieces.push(chunk);
            }
        } else {
            pieces.push(word.to_string());
        }

        for (index, piece) in pieces.into_iter().enumerate() {
            if index > 0 {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                    current.push_str(&piece);
                } else {
                    current.push_str(&piece);
                }
            } else if current.is_empty() {
                current.push_str(&piece);
            } else {
                let candidate = format!("{current} {piece}");
                if text_width(&candidate, font, size) <= max_width {
                    current = candidate;
                } else {
                    lines.push(std::mem::take(&mut current));
                    current.push_str(&piece);
                }
            }
        }
    }

    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn sample_doc() -> ResumeDocument {
        let mut doc = ResumeDocument::new("Alex Sample - Resume");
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
        doc.summary = "Builds small, reliable tools and tests them.".into();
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
                start: "2021".into(),
                end: "present".into(),
                is_current: true,
                bullets: vec![
                    "Built sample tools (with parentheses) and tested them.".into(),
                    "Wrote tests for every export.".into(),
                ],
                ..Default::default()
            },
            ExperienceEntry {
                id: "exp-2".into(),
                company: "Example Corp".into(),
                role: "Field Lead".into(),
                start: "March 2018".into(),
                end: "May 2020".into(),
                bullets: vec!["Led a crew of five.".into()],
                ..Default::default()
            },
        ];
        doc.earlier_work = vec![EarlierRole {
            role: "Groundskeeper".into(),
            company: "Sample Club".into(),
            dates: "2015 to 2018".into(),
        }];
        doc.education = vec![EducationEntry {
            institution: "Sample Valley High School".into(),
            degree: "High school diploma".into(),
            end: "2014".into(),
            ..Default::default()
        }];
        doc
    }

    fn pdf_text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    #[test]
    fn width_tables_have_one_entry_per_ascii_character() {
        assert_eq!(HELVETICA_WIDTHS.len(), 95);
        assert_eq!(HELVETICA_BOLD_WIDTHS.len(), 95);
        // Spot checks from the Helvetica and Helvetica-Bold AFM tables.
        assert_eq!(HELVETICA_WIDTHS[0], 278); // space
        assert_eq!(HELVETICA_WIDTHS[(b'A' - 32) as usize], 667);
        assert_eq!(HELVETICA_BOLD_WIDTHS[(b'A' - 32) as usize], 722);
        assert_eq!(HELVETICA_WIDTHS[94], 584); // ~
    }

    #[test]
    fn renders_a_valid_single_page_pdf_with_text() {
        let doc = sample_doc();
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/BaseFont /Helvetica "));
        assert!(text.contains("/BaseFont /Helvetica-Bold "));
        assert!(text.contains("/Encoding /WinAnsiEncoding"));
        assert!(text.contains("/Count 1"));
        assert!(text.contains("/Type /Page /Parent"));
        // Metadata carries the name only.
        assert!(text.contains("/Author (Alex Sample)"));
        assert!(text.contains("/Creator (ResumeHydra)"));
        // Real text in the content stream, with escaped parentheses.
        assert!(text.contains("(Alex Sample)"));
        assert!(text.contains("(Independent Developer, Sample Works)"));
        assert!(text.contains("Built sample tools"));
        assert!(text.contains("\\(with parentheses\\)"));
        assert!(text.contains("(Technical Skills)"));
        assert!(text.contains("Groundskeeper, Sample Club, 2015 to 2018"));
        // xref offset points at the xref table.
        let startxref_at = text.rfind("startxref\n").unwrap();
        let offset: usize = text[startxref_at + "startxref\n".len()..]
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(bytes[offset..].starts_with(b"xref\n"));
        // Every xref entry points at "N 0 obj".
        let xref = &text[offset..];
        let entries: Vec<&str> = xref
            .lines()
            .skip(3)
            .take_while(|line| !line.starts_with("trailer"))
            .collect();
        for (index, entry) in entries.iter().enumerate() {
            let entry_offset: usize = entry[..10].parse().unwrap();
            let expected = format!("{} 0 obj", index + 1);
            assert!(
                text[entry_offset..].starts_with(&expected),
                "object {index} offset is wrong"
            );
        }
    }

    #[test]
    fn long_resumes_split_across_pages() {
        let mut doc = sample_doc();
        doc.experience = vec![ExperienceEntry {
            id: "exp-long".into(),
            company: "Long Example Corp".into(),
            role: "Developer".into(),
            start: "2020".into(),
            end: "present".into(),
            is_current: true,
            bullets: (1..=120)
                .map(|index| {
                    format!(
                        "Bullet number {index}: shipped a small, reliable feature and wrote a test for it."
                    )
                })
                .collect(),
            ..Default::default()
        }];
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        let count_line = text
            .lines()
            .find(|line| line.contains("/Count ") && line.contains("/Kids"))
            .unwrap();
        let count: usize = count_line
            .split("/Count ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(count >= 2, "expected multiple pages, got {count}");
        assert_eq!(text.matches("/Type /Page /Parent").count(), count);
        assert_eq!(text.matches("/Type /Page /Parent").count() >= 2, true);
        assert!(text.contains("Bullet number 120"));
        assert!(text.contains("Bullet number 1:"));
    }

    #[test]
    fn page_count_matches_the_rendered_pdf() {
        let doc = sample_doc();
        assert_eq!(page_count(&doc), 1);
        let mut long = sample_doc();
        long.experience = vec![ExperienceEntry {
            id: "exp-long".into(),
            company: "Long Example Corp".into(),
            role: "Developer".into(),
            start: "2020".into(),
            end: "present".into(),
            is_current: true,
            bullets: (1..=120)
                .map(|index| format!("Bullet number {index}: shipped a small feature and wrote a test for it."))
                .collect(),
            ..Default::default()
        }];
        let bytes = render(&long).unwrap();
        let text = pdf_text(&bytes);
        let count_line = text
            .lines()
            .find(|line| line.contains("/Count ") && line.contains("/Kids"))
            .unwrap();
        let count: usize = count_line
            .split("/Count ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(page_count(&long) >= 2);
        assert_eq!(page_count(&long), count);
    }

    #[test]
    fn unicode_is_encoded_safely() {
        let mut doc = ResumeDocument::new("Unicode");
        doc.basics.name = "José Müller — 构建工具".into();
        doc.summary = "Speaks Español, Deutsch & 日本語.".into();
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        // WinAnsi octal escapes for é (0xE9) and ü (0xFC).
        assert!(text.contains("Jos\\351 M\\374ller"));
        assert!(text.contains("Espa\\361ol"));
        // Unsupported CJK is replaced with '?', never breaks the PDF.
        assert!(text.contains("?"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Count 1"));
    }

    #[test]
    fn empty_document_makes_a_valid_pdf_without_author() {
        let doc = ResumeDocument::new("");
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(!text.contains("/Author"));
        assert!(text.contains("/Title (Resume)"));
        assert!(text.ends_with("%%EOF\n"));
    }

    #[test]
    fn very_long_word_is_broken_not_lost() {
        let mut doc = ResumeDocument::new("Long word");
        doc.summary = format!("Start {} End", "x".repeat(400));
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.contains("End"));
        // The long word is split across several Tj operators.
        assert!(text.matches("(xxxxxxxxxx").count() > 3);
    }

    #[test]
    fn pdftotext_extracts_the_text_when_available() {
        let doc = sample_doc();
        let bytes = render(&doc).unwrap();
        let mut path = std::env::temp_dir();
        path.push(format!("resumehydra-pdf-test-{}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let output = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(&path)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&path);
        let output = match output {
            Ok(output) => output,
            Err(_) => return, // pdftotext is not installed; other tests cover the PDF.
        };
        assert!(
            output.status.success(),
            "pdftotext failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("Alex Sample"), "pdftotext text was: {text}");
        assert!(text.contains("Experience"));
        assert!(text.contains("Independent Developer, Sample Works"));
        assert!(text.contains("Built sample tools (with parentheses)"));
        assert!(text.contains("Languages: Rust, TypeScript, Go"));
        assert!(text.contains("High school diploma"));
    }
}
