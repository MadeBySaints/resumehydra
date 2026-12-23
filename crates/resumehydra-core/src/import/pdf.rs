//! PDF import: read the text layer of a PDF, rebuild visual lines from glyph
//! positions, then fill the resume model with simple heuristics.
//! The result is a best-effort draft; scanned image PDFs have no text layer.

use pdf_extract::{
    output_doc, Document as PdfDocument, MediaBox, OutputDev, OutputError, Transform,
};

use super::docx::{self, Para, Section};
use super::ImportError;
use crate::model::ResumeDocument;

const MAX_PDF_BYTES: usize = 25 * 1024 * 1024;
/// A gap wider than this many font sizes between glyphs is read as a space.
const GAP_FACTOR: f64 = 0.22;

#[derive(Debug, Clone)]
struct Glyph {
    page: u32,
    x: f64,
    y: f64,
    size: f64,
    width: f64,
    ch: String,
}

#[derive(Default)]
struct Collector {
    page: u32,
    glyphs: Vec<Glyph>,
}

fn glyph_size(trm: &Transform, font_size: f64) -> f64 {
    let x = font_size * (trm.m11 + trm.m21);
    let y = font_size * (trm.m12 + trm.m22);
    let a = (x * y).abs().sqrt();
    if a.is_finite() && a > 0.1 {
        a
    } else {
        font_size.abs().max(1.0)
    }
}

impl OutputDev for Collector {
    fn begin_page(
        &mut self,
        page_num: u32,
        _media_box: &MediaBox,
        _art_box: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.page = page_num;
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        ch: &str,
    ) -> Result<(), OutputError> {
        if ch.chars().all(|c| c.is_control()) {
            return Ok(());
        }
        let size = glyph_size(trm, font_size);
        self.glyphs.push(Glyph {
            page: self.page,
            x: trm.m31,
            y: trm.m32,
            size,
            width,
            ch: ch.to_string(),
        });
        Ok(())
    }
}

/// A visual text line rebuilt from glyphs, with its right edge and font size
/// for detecting wrapped lines.
#[derive(Debug, Clone)]
struct Line {
    text: String,
    right: f64,
    size: f64,
}

/// Normalize whitespace and expand common ligatures from embedded fonts.
fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' => out.push_str("ft"),
            '\u{FB06}' => out.push_str("st"),
            '\u{00AD}' => {}
            c if c.is_whitespace() => out.push(' '),
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_page_number(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    if lower.len() <= 2 && lower.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    lower.starts_with("page ") && lower.len() <= 16 && lower.chars().any(|c| c.is_ascii_digit())
}

fn collect_lines(glyphs: &mut [Glyph]) -> Vec<Line> {
    glyphs.sort_by(|a, b| {
        a.page
            .cmp(&b.page)
            .then(b.y.partial_cmp(&a.y).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut out = Vec::new();
    let mut i = 0;
    while i < glyphs.len() {
        let page = glyphs[i].page;
        let y = glyphs[i].y;
        let size = glyphs[i].size;
        let mut text = String::new();
        let mut last_end = f64::NEG_INFINITY;
        let mut last_width = 0.0;
        let mut right = f64::NEG_INFINITY;
        let mut max_size = size;
        let mut first = true;
        let mut j = i;
        while j < glyphs.len()
            && glyphs[j].page == page
            && (glyphs[j].y - y).abs() <= 0.5 * size.max(glyphs[j].size)
        {
            let g = &glyphs[j];
            max_size = max_size.max(g.size);
            if g.ch == " " || g.ch == "\u{a0}" {
                if !text.is_empty() && !text.ends_with(' ') {
                    text.push(' ');
                }
                last_end = g.x + g.width * g.size;
                last_width = g.width;
            } else {
                // Only trust a gap after a glyph with a sane width. Some PDFs
                // report zero width for descender and digit glyphs, which would
                // otherwise split words like "supervisor" into "Sup ervisor".
                if !first
                    && !text.is_empty()
                    && !text.ends_with(' ')
                    && last_width > 0.05
                    && g.x - last_end > g.size * GAP_FACTOR
                {
                    text.push(' ');
                }
                text.push_str(&g.ch);
                last_end = g.x + g.width * g.size;
                last_width = g.width;
                let width = if g.width > 0.05 { g.width } else { 0.5 };
                right = right.max(g.x + width * g.size);
                first = false;
            }
            j += 1;
        }
        let clean = normalize_text(&text);
        if !clean.is_empty() && !is_page_number(&clean) {
            out.push(Line {
                text: clean,
                right,
                size: max_size,
            });
        }
        i = j;
    }
    out
}

/// Some PDFs place glyphs badly inside links and email addresses (for example
/// "name@exa mple.c om"). Remove spaces inside link-like contact segments.
fn repair_contact_line(text: &str) -> String {
    text.split('|')
        .map(|segment| {
            let s = segment.trim();
            let lower = s.to_ascii_lowercase();
            let is_link = s.contains('@')
                || s.contains("://")
                || lower.starts_with("www.")
                || lower.contains(".com/")
                || lower.contains(".dev/")
                || lower.contains(".org/")
                || lower.contains(".net/");
            if is_link && s.contains(' ') {
                s.split_whitespace().collect::<String>()
            } else {
                s.to_string()
            }
        })
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

/// If the line starts with a bullet glyph, return the text after it.
fn split_bullet(text: &str) -> Option<&str> {
    let text = text.trim_start();
    for marker in ["•", "●", "○", "◦", "▪", "▫", "■", "□", "·", "–", "—", "*", "-"] {
        if let Some(rest) = text.strip_prefix(marker) {
            let spaced = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('\t'));
            let is_shape = matches!(marker, "•" | "●" | "○" | "◦" | "▪" | "▫" | "■" | "□");
            if spaced.is_none() && !is_shape {
                continue;
            }
            let rest = spaced.unwrap_or(rest).trim();
            if !rest.is_empty() {
                return Some(rest);
            }
        }
    }
    None
}

fn plain(text: impl Into<String>) -> Para {
    Para {
        style: String::new(),
        bullet: false,
        text: text.into(),
    }
}

fn bullet_para(text: impl Into<String>) -> Para {
    Para {
        style: String::new(),
        bullet: true,
        text: text.into(),
    }
}

fn is_unknown_heading(text: &str) -> bool {
    let text = text.trim();
    if text.len() < 8 || text.len() > 60 || text.ends_with(['.', ',', ';', ':']) {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 || words.len() > 6 {
        return false;
    }
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 6 && letters.iter().all(|c| c.is_uppercase())
}

/// Title-case section names that are not part of the fixed resume model.
fn is_common_custom_heading(text: &str) -> bool {
    let key = text
        .trim()
        .trim_end_matches(':')
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        key.as_str(),
        "additional information" | "work authorization" | "authorization" | "volunteer"
            | "volunteering" | "volunteer experience" | "awards" | "honors"
            | "awards & honors" | "awards and honors" | "languages" | "interests"
            | "hobbies" | "references" | "publications" | "training" | "courses"
            | "activities" | "leadership" | "accomplishments" | "achievements"
            | "professional development" | "security clearance"
    )
}

fn is_heading_at(lines: &[Line], index: usize) -> bool {
    let text = &lines[index].text;
    if split_bullet(text).is_some() {
        return false;
    }
    docx::classify_heading(text).is_some()
        || is_common_custom_heading(text)
        || is_unknown_heading(text)
}

/// Import a `.pdf` file into a new resume document.
pub fn import(bytes: &[u8]) -> Result<ResumeDocument, ImportError> {
    if bytes.is_empty() {
        return Err(ImportError("the file is empty".into()));
    }
    if bytes.len() > MAX_PDF_BYTES {
        return Err(ImportError(format!(
            "the PDF file is too large to import ({} bytes)",
            bytes.len()
        )));
    }
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|window| window == b"%PDF-") {
        return Err(ImportError(
            "not a valid PDF file: missing %PDF header".into(),
        ));
    }
    let doc = PdfDocument::load_mem(bytes)
        .map_err(|e| ImportError(format!("not a valid PDF file: {e}")))?;
    if doc.is_encrypted() {
        return Err(ImportError(
            "this PDF is password-protected; remove the password and try again".into(),
        ));
    }
    let mut collector = Collector::default();
    output_doc(&doc, &mut collector)
        .map_err(|e| ImportError(format!("could not read the PDF text: {e}")))?;
    let lines = collect_lines(&mut collector.glyphs);
    if lines.is_empty() {
        return Err(ImportError(
            "the PDF has no text to import; scanned image PDFs are not supported".into(),
        ));
    }
    let max_right = lines
        .iter()
        .map(|line| line.right)
        .fold(f64::NEG_INFINITY, f64::max);
    let paras = build_paras(&lines, max_right);

    docx::build_document(paras, Vec::new(), "PDF")
}

fn build_paras(lines: &[Line], max_right: f64) -> Vec<Para> {
    let mut paras: Vec<Para> = Vec::new();
    // The preamble holds the name, headline and contact details, so only
    // known section headings end it (an all-caps name is still a name).
    let first_known = lines.iter().position(|line| {
        split_bullet(&line.text).is_none() && docx::classify_heading(&line.text).is_some()
    });
    let first_heading = match first_known {
        Some(index) => index,
        None => (3..lines.len())
            .find(|&index| is_heading_at(lines, index))
            .unwrap_or(lines.len()),
    };

    for line in &lines[..first_heading] {
        let text = repair_contact_line(&line.text);
        if !text.is_empty() {
            paras.push(plain(text));
        }
    }

    let mut cursor = first_heading;
    while cursor < lines.len() {
        let heading_text = lines[cursor].text.trim().to_string();
        let kind = docx::classify_heading(&heading_text);
        let body_start = cursor + 1;
        let mut body_end = body_start;
        while body_end < lines.len() && !is_heading_at(lines, body_end) {
            body_end += 1;
        }
        let body = &lines[body_start..body_end];
        // A heading style lets the shared builder split custom sections too.
        paras.push(Para {
            style: "Heading1".to_string(),
            bullet: false,
            text: heading_text,
        });
        paras.extend(section_paras(kind, body, max_right));
        cursor = body_end;
    }
    paras
}

fn section_paras(kind: Option<Section>, body: &[Line], max_right: f64) -> Vec<Para> {
    match kind {
        Some(Section::Summary) => logical_lines(body, max_right, false)
            .into_iter()
            .map(|item| plain(item.text))
            .collect(),
        Some(Section::Skills) => skill_paras(body, max_right),
        Some(Section::Experience) => experience_paras(body, max_right),
        Some(Section::EarlierWork) => logical_lines(body, max_right, false)
            .into_iter()
            .map(|item| plain(item.text))
            .collect(),
        Some(Section::Projects) => logical_lines(body, max_right, false)
            .into_iter()
            .map(|item| Para {
                style: String::new(),
                bullet: item.bullet,
                text: item.text,
            })
            .collect(),
        Some(Section::Education) => education_paras(body, max_right),
        Some(Section::Certifications) => logical_lines(body, max_right, false)
            .into_iter()
            .map(|item| plain(item.text))
            .collect(),
        None => logical_lines(body, max_right, false)
            .into_iter()
            .map(|item| plain(item.text))
            .collect(),
    }
}

/// A logical line after wrapped visual lines are joined back together.
#[derive(Debug, Clone)]
struct Logical {
    text: String,
    bullet: bool,
    right: f64,
    size: f64,
}

const MONTH_WORDS: [&str; 24] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
];

fn last_word_lower(text: &str) -> String {
    text.split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_ascii_lowercase()
}

/// True when `line` looks like the wrapped rest of `prev`.
fn flows_into(prev: &Logical, line: &Line, max_right: f64) -> bool {
    if split_bullet(&line.text).is_some() {
        return false;
    }
    let next = line.text.trim();
    if next.is_empty() || docx::looks_like_url(next) {
        return false;
    }
    let first = next.chars().next().unwrap_or(' ');
    if first.is_lowercase() || matches!(first, ',' | ';' | ')' | ']') {
        return true;
    }
    let prev_text = prev.text.trim_end();
    if prev_text.ends_with([',', ';', '-', '–', '—', '/', '&', '(']) {
        return true;
    }
    let word = last_word_lower(prev_text);
    if MONTH_WORDS.contains(&word.as_str())
        || matches!(
            word.as_str(),
            "to" | "until"
                | "through"
                | "and"
                | "or"
                | "of"
                | "the"
                | "a"
                | "an"
                | "for"
                | "with"
                | "in"
                | "on"
                | "by"
                | "from"
        )
    {
        return true;
    }
    !prev.bullet
        && prev.right >= max_right - 2.5 * prev.size.max(1.0)
        && !prev_text.ends_with(['.', '!', '?', ':'])
}

fn append_wrapped(prev: &mut Logical, line: &Line) {
    let text = line.text.trim();
    if prev.text.ends_with(['-', '/']) {
        prev.text.push_str(text);
    } else {
        prev.text.push(' ');
        prev.text.push_str(text);
    }
    prev.right = line.right;
    prev.size = line.size;
}

fn logical_lines(body: &[Line], max_right: f64, date_starts_new_line: bool) -> Vec<Logical> {
    let mut out: Vec<Logical> = Vec::new();
    for line in body {
        let raw = line.text.trim();
        if raw.is_empty() {
            continue;
        }
        let bullet_text = split_bullet(raw);
        let is_date = docx::is_date_line(raw);
        if bullet_text.is_none()
            && !(date_starts_new_line && is_date)
            && !out.is_empty()
            && flows_into(out.last().unwrap(), line, max_right)
        {
            append_wrapped(out.last_mut().unwrap(), line);
            continue;
        }
        out.push(Logical {
            text: bullet_text.unwrap_or(raw).to_string(),
            bullet: bullet_text.is_some(),
            right: line.right,
            size: line.size,
        });
    }
    out
}

fn normalize_skill_text(text: &str) -> String {
    let cleaned = text
        .replace(['•', '●', '○', '◦', '▪', '▫', '■', '□', '·'], ",")
        .replace(" | ", ", ");
    let parts: Vec<&str> = cleaned
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(", ")
}

fn skill_paras(body: &[Line], max_right: f64) -> Vec<Para> {
    let mut out = Vec::new();
    for item in logical_lines(body, max_right, false) {
        let text = normalize_skill_text(&item.text);
        let text = docx::strip_bullet_marker(&text).trim();
        if !text.is_empty() {
            out.push(plain(text.to_string()));
        }
    }
    out
}

#[derive(Debug, Clone)]
enum ExpToken {
    Plain { text: String, right: f64, size: f64 },
    Bullet { text: String },
    Date(String),
}

/// If `text` is "<heading> <date range>", return the heading and the date part.
/// The date part must be a range or an open-ended date, so a bullet that ends
/// with a year is not split by mistake.
fn split_trailing_date(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if !docx::has_year(text) {
        return None;
    }
    for (index, _) in text.char_indices() {
        if index == 0 {
            continue;
        }
        let prev = text[..index].chars().last().unwrap_or(' ');
        if !prev.is_whitespace() {
            continue;
        }
        let prefix = text[..index].trim();
        let suffix = text[index..].trim();
        if prefix.is_empty() || suffix.is_empty() || !docx::is_date_line(suffix) {
            continue;
        }
        let (_, end, is_current) = docx::split_date_range(suffix);
        if end.is_empty() && !is_current {
            continue;
        }
        if !prefix.chars().any(|c| c.is_alphabetic()) || prefix.ends_with(['.', '?', '!']) {
            continue;
        }
        if prefix.split_whitespace().count() > 12 {
            continue;
        }
        let word = last_word_lower(prefix);
        if MONTH_WORDS.contains(&word.as_str())
            || matches!(
                word.as_str(),
                "in" | "since"
                | "from"
                | "until"
                | "to"
                | "by"
                | "of"
                | "at"
                | "on"
                | "for"
                | "about"
                | "over"
                | "than"
                | "through"
                | "and"
                | "or"
                | "with"
                    | "a"
                    | "an"
                    | "the"
            )
        {
            continue;
        }
        return Some((prefix.to_string(), suffix.to_string()));
    }
    None
}

/// Company and location lines under a date line, such as
/// "Sample Works, Sampletown, PA" or "Sample Landscaping (family business)".
fn looks_like_company(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 80 || text.ends_with(':') {
        return false;
    }
    if text.ends_with('.') {
        let last = last_word_lower(text);
        let abbrev = matches!(
            last.as_str(),
            "inc" | "co" | "corp" | "ltd" | "llc" | "llp" | "plc" | "company"
        );
        if !abbrev {
            return false;
        }
    }
    let words = text.split_whitespace().count();
    if words == 0 || words > 9 || docx::is_date_line(text) {
        return false;
    }
    text.contains(", ") || (words <= 6 && text.len() <= 44)
}

fn experience_tokens(body: &[Line], max_right: f64) -> Vec<ExpToken> {
    let mut tokens: Vec<ExpToken> = Vec::new();
    for line in body {
        let raw = line.text.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some(rest) = split_bullet(raw) {
            tokens.push(ExpToken::Bullet {
                text: rest.to_string(),
            });
            continue;
        }
        // Some PDFs separate company and city with a pipe: "Company | City, ST".
        let normalized = raw.replace(" | ", ", ");
        if let Some((head, date)) = split_trailing_date(&normalized) {
            tokens.push(ExpToken::Plain {
                text: head,
                right: f64::NEG_INFINITY,
                size: line.size,
            });
            tokens.push(ExpToken::Date(date));
            continue;
        }
        if docx::is_date_line(&normalized) {
            tokens.push(ExpToken::Date(normalized));
            continue;
        }
        let prev_logical = match tokens.last() {
            Some(ExpToken::Plain { text, right, size }) => Some(Logical {
                text: text.clone(),
                bullet: false,
                right: *right,
                size: *size,
            }),
            Some(ExpToken::Bullet { text }) => Some(Logical {
                text: text.clone(),
                bullet: true,
                right: f64::NEG_INFINITY,
                size: line.size,
            }),
            _ => None,
        };
        if let Some(mut prev) = prev_logical {
            if flows_into(&prev, line, max_right) {
                append_wrapped(&mut prev, line);
                match tokens.last_mut().unwrap() {
                    ExpToken::Plain { text, right, size } => {
                        *text = prev.text;
                        *right = prev.right;
                        *size = prev.size;
                    }
                    ExpToken::Bullet { text } => {
                        if text.ends_with(['-', '/']) {
                            text.push_str(line.text.trim());
                        } else {
                            text.push(' ');
                            text.push_str(line.text.trim());
                        }
                    }
                    ExpToken::Date(_) => {}
                }
                continue;
            }
        }
        tokens.push(ExpToken::Plain {
            text: normalized,
            right: line.right,
            size: line.size,
        });
    }
    tokens
}

/// True when a heading line is followed by a company line and then a date
/// line, as in "Role" / "Company, City, ST" / "Dates".
fn heading_chain_before_date(tokens: &[ExpToken], index: usize) -> bool {
    if !matches!(tokens.get(index), Some(ExpToken::Plain { .. })) {
        return false;
    }
    let mut k = index + 1;
    let mut saw_company = false;
    while let Some(ExpToken::Plain { text, .. }) = tokens.get(k) {
        let company_with_place = text.contains(", ") || {
            let last = last_word_lower(text);
            matches!(
                last.as_str(),
                "inc" | "co" | "corp" | "ltd" | "llc" | "llp" | "plc"
            )
        };
        if !company_with_place || !looks_like_company(text) {
            return false;
        }
        saw_company = true;
        k += 1;
    }
    saw_company && matches!(tokens.get(k), Some(ExpToken::Date(_)))
}

fn append_heading_text(out: &mut Vec<Para>, text: &str) {
    if let Some(last) = out.last_mut() {
        if !last.bullet {
            last.text.push_str(", ");
            last.text.push_str(text);
            return;
        }
    }
    out.push(plain(text.to_string()));
}

fn experience_paras(body: &[Line], max_right: f64) -> Vec<Para> {
    let tokens = experience_tokens(body, max_right);
    let mut out: Vec<Para> = Vec::new();
    let mut bullets_started = false;
    let mut after_date = false;
    let mut pending_heading = false;
    let mut loose_heading = false;
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            ExpToken::Date(date) => {
                // Many PDFs put the company line after the date. Fold the
                // company into the heading line before the date so the shared
                // parser reads heading + company + dates as one entry.
                if let Some(ExpToken::Plain { text, .. }) = tokens.get(index + 1) {
                    if looks_like_company(text) {
                        if pending_heading {
                            append_heading_text(&mut out, text);
                        } else {
                            out.push(plain(text.clone()));
                        }
                        out.push(plain(date.clone()));
                        bullets_started = true;
                        after_date = false;
                        pending_heading = false;
                        loose_heading = false;
                        index += 2;
                        continue;
                    }
                }
                out.push(plain(date.clone()));
                after_date = true;
                bullets_started = false;
                pending_heading = false;
                loose_heading = false;
                index += 1;
            }
            ExpToken::Bullet { text } => {
                out.push(bullet_para(text.clone()));
                bullets_started = true;
                after_date = false;
                pending_heading = false;
                loose_heading = false;
                index += 1;
            }
            ExpToken::Plain { text, .. } => {
                let next_is_date = matches!(tokens.get(index + 1), Some(ExpToken::Date(_)));
                let starts_heading =
                    next_is_date || heading_chain_before_date(&tokens, index);
                if starts_heading {
                    if loose_heading {
                        append_heading_text(&mut out, text);
                    } else {
                        out.push(plain(text.clone()));
                    }
                    bullets_started = false;
                    after_date = false;
                    pending_heading = next_is_date;
                    loose_heading = true;
                } else if bullets_started || after_date {
                    let is_summary =
                        after_date && !bullets_started && text.trim_end().ends_with('.');
                    if is_summary {
                        out.push(plain(text.clone()));
                    } else {
                        out.push(bullet_para(text.clone()));
                    }
                    bullets_started = true;
                    after_date = false;
                    pending_heading = false;
                    loose_heading = false;
                } else if loose_heading {
                    append_heading_text(&mut out, text);
                    pending_heading = false;
                } else {
                    out.push(plain(text.clone()));
                    pending_heading = false;
                    loose_heading = true;
                }
                index += 1;
            }
        }
    }
    out
}

fn normalize_education_line(text: &str) -> String {
    let (head, date) = match split_trailing_date(text) {
        Some((head, date)) => (head, Some(date)),
        None => (text.trim().to_string(), None),
    };
    let head = head
        .replace(" — ", ", ")
        .replace(" – ", ", ")
        .replace(" | ", ", ")
        .replace(" - ", ", ");
    let head = head
        .trim()
        .trim_end_matches([',', '|', ';'])
        .trim()
        .to_string();
    match date {
        Some(date) => format!("{head}, {date}"),
        None => head,
    }
}

fn education_paras(body: &[Line], max_right: f64) -> Vec<Para> {
    let mut out = Vec::new();
    let mut buffer: Vec<String> = Vec::new();
    let flush = |buffer: &mut Vec<String>, out: &mut Vec<Para>| {
        if buffer.is_empty() {
            return;
        }
        let joined = buffer.join(", ");
        buffer.clear();
        let normalized = normalize_education_line(&joined);
        if !normalized.is_empty() {
            out.push(plain(normalized));
        }
    };
    for item in logical_lines(body, max_right, false) {
        let text = item.text.trim();
        if text.is_empty() {
            continue;
        }
        let lower = text.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "upper secondary education" | "secondary education" | "some college"
        ) {
            continue;
        }
        buffer.push(text.to_string());
        if split_trailing_date(text).is_some() || docx::is_date_line(text) {
            flush(&mut buffer, &mut out);
        }
    }
    flush(&mut buffer, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ligatures_and_spaces_are_normalized() {
        assert_eq!(
            normalize_text("O\u{FB03}ce  \u{FB01}eld   work"),
            "Office field work"
        );
        assert_eq!(normalize_text("re\u{00AD}port"), "report");
    }

    #[test]
    fn contact_links_lose_stray_spaces() {
        assert_eq!(
            repair_contact_line("Sampletown, PA | 555 0101 | jordan@exa mple.c om"),
            "Sampletown, PA | 555 0101 | jordan@example.com"
        );
        assert_eq!(
            repair_contact_line("example.dev | github.com/sample user"),
            "example.dev | github.com/sampleuser"
        );
    }

    #[test]
    fn bullet_glyphs_are_recognized() {
        assert_eq!(split_bullet("• Built a thing"), Some("Built a thing"));
        assert_eq!(split_bullet("•Built a thing"), Some("Built a thing"));
        assert_eq!(split_bullet("- Did work"), Some("Did work"));
        assert_eq!(split_bullet("-5 degrees"), None);
        assert_eq!(split_bullet("Plain line"), None);
    }

    #[test]
    fn trailing_dates_split_from_headings() {
        assert_eq!(
            split_trailing_date("Sample Role September 2025 – September 2026"),
            Some((
                "Sample Role".to_string(),
                "September 2025 – September 2026".to_string()
            ))
        );
        assert_eq!(
            split_trailing_date("Helper 2012 – 2019 (seasonal)"),
            Some(("Helper".to_string(), "2012 – 2019 (seasonal)".to_string()))
        );
        assert_eq!(split_trailing_date("Released 12 tools in 2020"), None);
        assert_eq!(split_trailing_date("September 2025 – September 2026"), None);
    }

    #[test]
    fn bad_input_returns_errors_not_panics() {
        assert!(import(b"").is_err());
        assert!(import(b"not a pdf").is_err());
        assert!(import(b"%PDF-1.4 broken bytes").is_err());
    }

    #[test]
    fn exported_pdf_round_trips_through_the_importer() {
        use crate::export::docx::{job_heading, render as export_docx};
        use crate::export::pdf::render as export_pdf;
        use crate::model::*;

        let mut doc = ResumeDocument::new("Jordan Example - Resume");
        doc.basics = Basics {
            name: "Jordan Example".into(),
            headline: "Software Engineer | Builder".into(),
            email: "jordan@example.com".into(),
            phone: "+1 555 0101".into(),
            location: "Sampletown, PA 18000".into(),
            website: "example.dev".into(),
            profiles: vec![Profile {
                network: "GitHub".into(),
                username: "jordanexample".into(),
                url: "github.com/jordanexample".into(),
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
            url: "example.dev/sampletool".into(),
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
            items: vec!["Mentored new builders.".into()],
        }];

        // A DOCX export is only used to confirm the shared heading helpers.
        let _ = job_heading;
        let docx_bytes = export_docx(&doc).expect("docx export");
        assert!(docx::import(&docx_bytes).is_ok());

        let pdf = export_pdf(&doc).expect("pdf export");
        let imported = import(&pdf).expect("pdf import");
        assert_eq!(imported.basics.name, "Jordan Example");
        assert_eq!(imported.basics.headline, "Software Engineer | Builder");
        assert_eq!(imported.basics.email, "jordan@example.com");
        assert_eq!(imported.basics.phone, "+1 555 0101");
        assert_eq!(imported.basics.location, "Sampletown, PA 18000");
        assert_eq!(imported.summary, doc.summary);
        assert_eq!(imported.skills.len(), 2);
        assert_eq!(imported.skills[0].name, "Languages");
        assert_eq!(imported.skills[0].keywords, doc.skills[0].keywords);
        assert_eq!(imported.skills[1].name, "Infrastructure");
        assert_eq!(imported.experience.len(), 2);
        assert_eq!(imported.experience[0].role, "Independent Developer");
        assert_eq!(imported.experience[0].company, "Sample Works");
        assert_eq!(imported.experience[0].start, "2021");
        assert_eq!(imported.experience[0].end, "present");
        assert!(imported.experience[0].is_current);
        assert_eq!(imported.experience[0].summary, "Builds sample products.");
        assert_eq!(imported.experience[0].bullets.len(), 2);
        assert_eq!(imported.experience[1].role, "Field Lead");
        assert_eq!(imported.experience[1].company, "Example Corp");
        assert_eq!(imported.experience[1].location, "Sampletown, PA");
        assert_eq!(imported.experience[1].start, "March 2018");
        assert_eq!(imported.experience[1].end, "May 2020");
        assert_eq!(imported.experience[1].bullets, vec!["Led a crew of five."]);
        assert_eq!(imported.earlier_work.len(), 1);
        assert_eq!(imported.earlier_work[0].role, "Groundskeeper");
        assert_eq!(imported.earlier_work[0].dates, "2015 to 2018");
        assert_eq!(imported.projects.len(), 1);
        assert_eq!(imported.projects[0].name, "SampleTool");
        assert_eq!(imported.projects[0].url, "example.dev/sampletool");
        assert_eq!(imported.projects[0].tech, doc.projects[0].tech);
        assert_eq!(imported.education.len(), 1);
        assert_eq!(imported.education[0].degree, "High school diploma");
        assert_eq!(imported.education[0].institution, "Sample Valley High School");
        assert_eq!(imported.education[0].end, "2014");
        assert_eq!(imported.certifications.len(), 1);
        assert_eq!(imported.certifications[0].name, "Sample Certificate");
        assert_eq!(imported.custom_sections.len(), 1);
        assert_eq!(imported.custom_sections[0].title, "Volunteering");
        assert_eq!(imported.custom_sections[0].items, vec!["Mentored new builders."]);
    }

    fn visual(text: &str, right: f64, size: f64) -> Line {
        Line {
            text: text.to_string(),
            right,
            size,
        }
    }

    #[test]
    fn plain_lines_from_an_indeed_style_pdf_import_as_a_draft() {
        let lines = vec![
            visual("RILEY EXAMPLE", 250.0, 22.0),
            visual("Equipment Operator & Supervisor", 300.0, 10.5),
            visual(
                "Sampletown, PA 18000 | +1 555 0100 | riley@exa mple.c om",
                300.0,
                9.0,
            ),
            visual("SUMMARY", 80.0, 11.5),
            visual("Operator with 15+ years in field work.", 500.0, 10.0),
            visual("WORK EXPERIENCE", 130.0, 11.5),
            visual(
                "Field Supervisor September 2025 – September 2026",
                569.0,
                10.0,
            ),
            visual("Example Works, Sampletown, PA", 230.0, 10.0),
            visual("Oversaw daily operations for a regional office", 430.0, 10.0),
            visual("Led weekly meetings and tracked key results", 380.0, 10.0),
            visual("Helper 2012 – 2019 (seasonal)", 300.0, 10.0),
            visual("Sample Landscaping (family business)", 250.0, 10.0),
            visual("Planned daily work for a small crew", 300.0, 10.0),
            visual("EDUCATION", 100.0, 11.5),
            visual(
                "High school — Sample Valley Jshs, Sampletown, PA | September 1997 – June 2003",
                520.0,
                10.0,
            ),
            visual("LICENSES AND CERTIFICATIONS", 195.0, 11.5),
            visual("Driver's License", 80.0, 10.0),
            visual("ADDITIONAL INFORMATION", 180.0, 10.0),
            visual("Fork Lift", 50.0, 10.0),
        ];
        let max_right = lines
            .iter()
            .map(|line| line.right)
            .fold(f64::NEG_INFINITY, f64::max);
        let paras = build_paras(&lines, max_right);
        let imported = docx::build_document(paras, Vec::new(), "PDF").expect("import");
        assert_eq!(imported.basics.name, "RILEY EXAMPLE");
        assert_eq!(imported.basics.headline, "Equipment Operator & Supervisor");
        assert_eq!(imported.basics.email, "riley@example.com");
        assert_eq!(imported.basics.location, "Sampletown, PA 18000");
        assert_eq!(imported.summary, "Operator with 15+ years in field work.");
        assert_eq!(imported.experience.len(), 2);
        assert_eq!(imported.experience[0].role, "Field Supervisor");
        assert_eq!(imported.experience[0].company, "Example Works");
        assert_eq!(imported.experience[0].location, "Sampletown, PA");
        assert_eq!(imported.experience[0].start, "September 2025");
        assert_eq!(imported.experience[0].end, "September 2026");
        assert_eq!(imported.experience[0].bullets.len(), 2);
        assert_eq!(imported.experience[1].role, "Helper");
        assert_eq!(
            imported.experience[1].company,
            "Sample Landscaping (family business)"
        );
        assert_eq!(imported.experience[1].start, "2012");
        assert_eq!(imported.experience[1].end, "2019 (seasonal)");
        assert_eq!(
            imported.experience[1].bullets,
            vec!["Planned daily work for a small crew"]
        );
        assert_eq!(imported.education.len(), 1);
        assert_eq!(imported.education[0].degree, "High school");
        assert_eq!(
            imported.education[0].institution,
            "Sample Valley Jshs, Sampletown, PA"
        );
        assert_eq!(imported.education[0].start, "September 1997");
        assert_eq!(imported.education[0].end, "June 2003");
        assert_eq!(imported.certifications.len(), 1);
        assert_eq!(imported.certifications[0].name, "Driver's License");
        assert_eq!(imported.custom_sections.len(), 1);
        assert_eq!(imported.custom_sections[0].title, "ADDITIONAL INFORMATION");
        assert_eq!(imported.custom_sections[0].items, vec!["Fork Lift"]);
    }

    #[test]
    fn title_case_pdf_lines_keep_experience_education_and_certifications() {
        let lines = vec![
            visual("Taylor Example", 200.0, 20.0),
            visual(
                "Equipment Operator & Supervisor with over a decade of experience in public course and private",
                540.0,
                10.5,
            ),
            visual(
                "country club settings. Experienced utility pole inspection foreman.",
                430.0,
                10.5,
            ),
            visual(
                "Sampletown, PA 18000 | +1 555 0100 | taylor@example.com",
                320.0,
                9.0,
            ),
            visual("Summary", 60.0, 12.0),
            visual("Versatile supervisor with 20+ years of experience.", 450.0, 10.0),
            visual("Work Authorization", 140.0, 12.0),
            visual("Authorized to work in the US for any employer", 420.0, 10.0),
            visual("Work Experience", 120.0, 12.0),
            visual("Equipment Operator", 130.0, 11.0),
            visual("Example Country Club | Sampletown, PA", 230.0, 10.5),
            visual("• Performed turf and grounds care.", 420.0, 10.0),
            visual("Field Supervisor", 100.0, 11.0),
            visual("Example Works | Sampletown, PA", 210.0, 10.5),
            visual("September 2025", 100.0, 10.0),
            visual("• Oversaw daily operations for a regional office", 430.0, 10.0),
            visual("Education", 80.0, 12.0),
            visual("High school", 80.0, 11.0),
            visual("Sample Valley Jshs | Sampletown, PA", 220.0, 10.5),
            visual("September 1997 to June 2003", 180.0, 10.0),
            visual("Upper secondary education", 150.0, 10.0),
            visual("Licenses and Certifications", 190.0, 12.0),
            visual("Driver's License", 90.0, 11.0),
            visual("Skills", 50.0, 12.0),
            visual("Talent Acquisition DOT Compliance", 300.0, 10.0),
            visual("Additional Information", 170.0, 12.0),
            visual("Machine Skills", 100.0, 11.0),
            visual("Fork Lift", 50.0, 10.0),
        ];
        let max_right = lines
            .iter()
            .map(|line| line.right)
            .fold(f64::NEG_INFINITY, f64::max);
        let paras = build_paras(&lines, max_right);
        let imported = docx::build_document(paras, Vec::new(), "PDF").expect("import");
        assert_eq!(
            imported.basics.headline,
            "Equipment Operator & Supervisor with over a decade of experience in public course and private country club settings. Experienced utility pole inspection foreman."
        );
        assert_eq!(imported.basics.email, "taylor@example.com");
        assert_eq!(imported.basics.location, "Sampletown, PA 18000");
        assert_eq!(imported.summary, "Versatile supervisor with 20+ years of experience.");
        assert_eq!(imported.experience.len(), 2);
        assert_eq!(imported.experience[0].role, "Equipment Operator");
        assert_eq!(imported.experience[0].company, "Example Country Club");
        assert_eq!(imported.experience[0].location, "Sampletown, PA");
        assert_eq!(imported.experience[0].bullets.len(), 1);
        assert_eq!(imported.experience[1].role, "Field Supervisor");
        assert_eq!(imported.experience[1].company, "Example Works");
        assert_eq!(imported.experience[1].location, "Sampletown, PA");
        assert_eq!(imported.experience[1].start, "September 2025");
        assert_eq!(imported.experience[1].end, "");
        assert_eq!(imported.experience[1].bullets.len(), 1);
        assert_eq!(imported.education.len(), 1);
        assert_eq!(imported.education[0].degree, "High school");
        assert_eq!(
            imported.education[0].institution,
            "Sample Valley Jshs, Sampletown, PA"
        );
        assert_eq!(imported.education[0].start, "September 1997");
        assert_eq!(imported.education[0].end, "June 2003");
        assert_eq!(imported.certifications.len(), 1);
        assert_eq!(imported.certifications[0].name, "Driver's License");
        assert_eq!(imported.skills.len(), 1);
        assert_eq!(
            imported.skills[0].keywords,
            vec!["Talent Acquisition DOT Compliance"]
        );
        assert_eq!(imported.custom_sections.len(), 2);
        assert_eq!(imported.custom_sections[0].title, "Work Authorization");
        assert_eq!(
            imported.custom_sections[0].items,
            vec!["Authorized to work in the US for any employer"]
        );
        assert_eq!(imported.custom_sections[1].title, "Additional Information");
        assert_eq!(
            imported.custom_sections[1].items,
            vec!["Machine Skills", "Fork Lift"]
        );
    }
}
