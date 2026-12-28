//! PDF export.
//!
//! The output is a single-column, US Letter PDF with a real text layer. Text
//! is set in bundled Noto Sans fonts (regular, bold, italic and CJK fallbacks)
//! embedded as subsets with a ToUnicode map, so text in the supported scripts
//! (accented Latin, Cyrillic, Chinese, Japanese, Korean) stays readable and
//! copyable; other characters show as `?` and are reported in `ExportWarning`.
//! There are no images or hidden text. Lines are
//! wrapped by measured character widths and split across pages as needed.

use super::docx::{contact_line, date_range, earlier_line, education_line, join_comma, job_heading};
use super::pdf_text::{write_pdf, PdfInfo, Style, TextEngine};
use super::{ExportError, ExportWarning};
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
    render_with_warnings(doc).map(|(bytes, _)| bytes)
}

/// Render a resume document as PDF bytes and report any missing-glyph warning.
pub fn render_with_warnings(
    doc: &ResumeDocument,
) -> Result<(Vec<u8>, ExportWarning), ExportError> {
    let layout = compose(doc);
    let name = doc.basics.name.trim();
    let title = if !doc.title.trim().is_empty() {
        doc.title.trim()
    } else if !name.is_empty() {
        name
    } else {
        "Resume"
    };
    let info = PdfInfo {
        title: title.to_string(),
        author: if name.is_empty() {
            String::new()
        } else {
            name.to_string()
        },
    };
    let bytes = write_pdf(&layout.pages, &layout.fonts, PAGE_W, PAGE_H, &info)?;
    let warning = ExportWarning {
        missing_chars: layout.fonts.missing_chars(),
    };
    Ok((bytes, warning))
}

/// Number of pages this resume takes in the exported PDF. The app shows it in
/// the length guide. It never limits or trims the resume.
pub fn page_count(doc: &ResumeDocument) -> usize {
    compose(doc).pages.len()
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
    fn style(self) -> Style {
        match self {
            Font::Regular => Style::Regular,
            Font::Bold => Style::Bold,
            Font::Oblique => Style::Oblique,
        }
    }
}

struct Layout {
    pages: Vec<String>,
    fonts: TextEngine,
    y: f32,
}

impl Layout {
    fn new() -> Self {
        Self {
            pages: vec![String::new()],
            fonts: TextEngine::new(),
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
        let runs = self.fonts.encode(text, font.style());
        let page = self.pages.last_mut().unwrap();
        if let Some([r, g, b]) = color {
            page.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\n"));
        }
        let mut ops = String::new();
        for (index, hex) in &runs {
            ops.push_str(&format!("/F{} {} Tf <{}> Tj ", index + 1, number(size), hex));
        }
        page.push_str(&format!(
            "BT 1 0 0 1 {:.2} {:.2} Tm {}ET\n",
            x, baseline, ops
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
        for line in wrap_text(text, font, size, max_width, &self.fonts) {
            self.line(x, font, size, &line, color);
        }
    }

    fn bullet(&mut self, text: &str) {
        let size = BODY_SIZE;
        let leading = size * 1.32;
        let indent = 16.0;
        let lines = wrap_text(text, Font::Regular, size, CONTENT_W - indent, &self.fonts);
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

fn text_width(text: &str, font: Font, size: f32, fonts: &TextEngine) -> f32 {
    fonts.text_width(text, font.style(), size)
}

fn wrap_text(
    text: &str,
    font: Font,
    size: f32,
    max_width: f32,
    fonts: &TextEngine,
) -> Vec<String> {
    let a = max_width.max(20.0);
    let max_width = a;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
        // Break a word that is wider than the line into pieces.
        let mut pieces: Vec<String> = Vec::new();
        if text_width(word, font, size, fonts) > max_width {
            let mut chunk = String::new();
            for ch in word.chars() {
                let mut test = chunk.clone();
                test.push(ch);
                if text_width(&test, font, size, fonts) > max_width && !chunk.is_empty() {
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
                if text_width(&candidate, font, size, fonts) <= max_width {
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

    fn extracted_text(bytes: &[u8]) -> String {
        match pdf_extract::extract_text_from_mem(bytes) {
            Ok(text) => text,
            Err(error) => panic!("cannot extract PDF text: {error}"),
        }
    }

    #[test]
    fn text_width_scales_with_size_and_handles_non_latin() {
        let engine = TextEngine::new();
        let small = engine.text_width("Resume", Style::Regular, 10.0);
        let large = engine.text_width("Resume", Style::Regular, 20.0);
        assert!((large - 2.0 * small).abs() < 0.01);
        let cjk = engine.text_width("李华", Style::Regular, 10.0);
        assert!(cjk >= 20.0, "CJK glyphs should be about one em wide: {cjk}");
    }

    #[test]
    fn unsupported_characters_produce_a_warning_and_supported_text_is_clean() {
        let mut doc = sample_doc();
        doc.basics.name = "Alex 😀".into();
        doc.summary = "مرحبا".into();
        let (_, warning) = render_with_warnings(&doc).unwrap();
        assert!(warning.missing_chars.contains(&'😀'));
        assert!(warning.missing_chars.contains(&'م'));
        let message = warning.message().expect("missing glyphs must warn");
        assert!(message.is_ascii(), "message must be ASCII: {message}");

        let mut clean = sample_doc();
        clean.basics.name = "José Дмитрий 李华 한글".into();
        let (_, warning) = render_with_warnings(&clean).unwrap();
        assert!(warning.is_empty());
        assert!(warning.message().is_none());
    }

    #[test]
    fn renders_a_valid_single_page_pdf_with_text() {
        let doc = sample_doc();
        let bytes = render(&doc).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Type /Catalog"));
        // Text is set in embedded subset fonts, not standard Helvetica.
        assert!(text.contains("/Subtype /Type0"));
        assert!(text.contains("/Subtype /CIDFontType2"));
        assert!(text.contains("/Encoding /Identity-H"));
        assert!(text.contains("/FontFile2"));
        assert!(text.contains("/ToUnicode"));
        assert!(text.contains("/Count 1"));
        assert!(text.contains("/Type /Page /Parent"));
        // Metadata carries the name only.
        assert!(text.contains("/Author (Alex Sample)"));
        assert!(text.contains("/Creator (ResumeHydra)"));
        // The text layer holds the resume text, with parentheses intact.
        let extracted = extracted_text(&bytes);
        for expected in [
            "Alex Sample",
            "Independent Developer, Sample Works",
            "Built sample tools (with parentheses)",
            "Technical Skills",
            "Groundskeeper, Sample Club, 2015 to 2018",
        ] {
            assert!(
                extracted.contains(expected),
                "missing {expected:?} in PDF text: {extracted}"
            );
        }
        // xref offset points at the xref table. Fonts are binary, so offsets
        // are read from the raw bytes, not from the lossy text view.
        let marker = b"startxref\n";
        let startxref_at = bytes
            .windows(marker.len())
            .rposition(|window| window == marker)
            .unwrap();
        let tail = std::str::from_utf8(&bytes[startxref_at + marker.len()..]).unwrap();
        let offset: usize = tail.lines().next().unwrap().trim().parse().unwrap();
        assert!(bytes[offset..].starts_with(b"xref\n"));
        // Every xref entry points at "N 0 obj".
        let xref = std::str::from_utf8(&bytes[offset..]).unwrap();
        let entries: Vec<&str> = xref
            .lines()
            .skip(3)
            .take_while(|line| !line.starts_with("trailer"))
            .collect();
        for (index, entry) in entries.iter().enumerate() {
            let entry_offset: usize = entry[..10].parse().unwrap();
            let expected = format!("{} 0 obj", index + 1);
            assert!(
                bytes[entry_offset..].starts_with(expected.as_bytes()),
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
        assert!(text.matches("/Type /Page /Parent").count() >= 2);
        let extracted = extracted_text(&bytes);
        assert!(extracted.contains("Bullet number 120"));
        assert!(extracted.contains("Bullet number 1:"));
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
    fn non_latin_text_survives_in_the_pdf() {
        let mut doc = ResumeDocument::new("Unicode");
        doc.basics.name = "José Müller 李华".into();
        doc.basics.headline = "Разработчик • エンジニア • 김민수".into();
        doc.summary = "Speaks Español, Deutsch, 日本語 and 한국어. Straße, Łódź.".into();
        doc.experience = vec![ExperienceEntry {
            id: "exp-unicode".into(),
            company: "Acme 公司".into(),
            role: "Разработчик".into(),
            start: "2021".into(),
            end: "present".into(),
            is_current: true,
            bullets: vec![
                "Improved 日本語 support for 李华 and 한글 customers.".into(),
                "Сделал тесты для 构建工具.".into(),
            ],
            ..Default::default()
        }];
        let bytes = render(&doc).unwrap();
        let raw = pdf_text(&bytes);
        assert!(raw.starts_with("%PDF-1.4"));
        assert!(raw.ends_with("%%EOF\n"));
        assert!(raw.contains("/ToUnicode"));
        // Non-Latin metadata is stored as UTF-16BE, not as question marks.
        assert!(raw.contains("/Author <FEFF"));
        assert!(!raw.contains("Jos?"));
        let extracted = extracted_text(&bytes);
        for expected in [
            "José Müller 李华",
            "Разработчик",
            "エンジニア",
            "김민수",
            "Español",
            "Straße",
            "Łódź",
            "日本語",
            "한국어",
            "Acme 公司",
            "构建工具",
            "한글",
        ] {
            assert!(
                extracted.contains(expected),
                "missing {expected:?} in PDF text: {extracted}"
            );
        }
        assert!(!extracted.contains('?'), "PDF text has a question mark: {extracted}");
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
        let extracted = extracted_text(&bytes);
        assert!(extracted.contains("Start"));
        assert!(extracted.contains("End"));
        // The long word is split across several text-show operators.
        assert!(text.matches(" Tj ").count() > 3);
    }

    #[test]
    fn pdftotext_extracts_the_text_when_available() {
        let doc = sample_doc();
        let bytes = render(&doc).unwrap();
        let mut path = std::env::temp_dir();
        path.push(format!("resumehydra-pdf-test-{}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let output = std::process::Command::new("pdftotext")
            .arg("-enc")
            .arg("UTF-8")
            .arg("-layout")
            .arg(&path)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&path);
        let output = match output {
            Ok(output) => output,
            Err(_) => {
                eprintln!("skipping PDF text extraction test: pdftotext is not installed");
                return;
            }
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

    #[test]
    fn pdftotext_reads_non_latin_text_when_available() {
        let mut doc = ResumeDocument::new("Unicode");
        doc.basics.name = "José Müller 李华".into();
        doc.summary = "Дмитрий, 山田, 김민수. Straße.".into();
        let bytes = render(&doc).unwrap();
        let mut path = std::env::temp_dir();
        path.push(format!("resumehydra-pdf-unicode-test-{}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let output = std::process::Command::new("pdftotext")
            .arg("-enc")
            .arg("UTF-8")
            .arg("-layout")
            .arg(&path)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&path);
        let output = match output {
            Ok(output) => output,
            Err(_) => {
                eprintln!("skipping PDF text extraction test: pdftotext is not installed");
                return;
            }
        };
        assert!(
            output.status.success(),
            "pdftotext failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stdout);
        for expected in ["José Müller 李华", "Дмитрий", "山田", "김민수", "Straße"] {
            assert!(
                text.contains(expected),
                "pdftotext missed {expected:?}: {text}"
            );
        }
    }
}
