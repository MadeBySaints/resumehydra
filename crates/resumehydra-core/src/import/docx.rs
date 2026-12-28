//! DOCX import: read paragraphs from `word/document.xml` and from headers
//! and footers, then fill the resume model with simple, predictable rules.
//! The result is a best-effort draft; importers should always review it.

use std::io::{Cursor, Read, Seek};

use roxmltree::{Document as XmlDoc, Node};
use zip::ZipArchive;

use super::ImportError;
use crate::model::*;
use crate::{new_id, now_rfc3339};

const MAX_ENTRY_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;
/// Total decompressed bytes the importer reads across all parts (the main
/// document plus headers and footers). This stops a crafted DOCX from
/// expanding to gigabytes while still allowing large real resumes.
const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
/// Maximum number of header and footer XML parts processed.
const MAX_HEADER_FOOTER_PARTS: usize = 64;

#[derive(Debug, Clone, Default)]
pub(crate) struct Para {
    pub(crate) style: String,
    pub(crate) bullet: bool,
    pub(crate) text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Summary,
    Skills,
    Experience,
    EarlierWork,
    Projects,
    Education,
    Certifications,
}

/// Import a `.docx` file into a new resume document.
pub fn import(bytes: &[u8]) -> Result<ResumeDocument, ImportError> {
    if bytes.is_empty() {
        return Err(ImportError("the file is empty".into()));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| ImportError(format!("not a valid DOCX file: {e}")))?;
    if archive.len() > MAX_ENTRIES {
        return Err(ImportError(format!(
            "the DOCX file has too many parts ({})",
            archive.len()
        )));
    }

    let mut names = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|e| ImportError(format!("not a valid DOCX file: {e}")))?;
        names.push(file.name().to_string());
    }

    let doc_index = names
        .iter()
        .position(|name| name == "word/document.xml")
        .ok_or_else(|| ImportError("the DOCX file has no word/document.xml".into()))?;
    let mut budget = ReadBudget::new();
    let document_xml = read_entry(&mut archive, doc_index, &mut budget)?;
    let document_text = String::from_utf8_lossy(&document_xml).into_owned();
    let paras = parse_paragraphs(&document_text)?;

    // Header and footer text often holds contact details.
    let mut extra_texts: Vec<String> = Vec::new();
    let mut extra_parts = 0usize;
    for (index, name) in names.iter().enumerate() {
        let lower = name.to_ascii_lowercase();
        let is_header = lower.starts_with("word/header")
            && lower.ends_with(".xml")
            && !lower.contains(".rels");
        let is_footer = lower.starts_with("word/footer")
            && lower.ends_with(".xml")
            && !lower.contains(".rels");
        if (is_header || is_footer) && index != doc_index {
            extra_parts += 1;
            if extra_parts > MAX_HEADER_FOOTER_PARTS {
                return Err(ImportError(format!(
                    "the DOCX file has too many headers or footers ({extra_parts})"
                )));
            }
            let data = read_entry(&mut archive, index, &mut budget)?;
            let xml = String::from_utf8_lossy(&data);
            if let Ok(extra) = parse_paragraphs(&xml) {
                extra_texts.extend(
                    extra
                        .into_iter()
                        .map(|p| p.text)
                        .filter(|text| !text.trim().is_empty()),
                );
            }
        }
    }

    build_document(paras, extra_texts, "DOCX")
}

/// Fill a new resume from a flat list of paragraphs. Shared by the DOCX and
/// PDF importers. `label` names the file type in error messages.
pub(crate) fn build_document(
    paras: Vec<Para>,
    extra_texts: Vec<String>,
    label: &str,
) -> Result<ResumeDocument, ImportError> {
    let mut basics = Basics::default();
    let mut headings = Headings::default();
    let mut summary = String::new();
    let mut skills = Vec::new();
    let mut experience = Vec::new();
    let mut earlier_work = Vec::new();
    let mut projects = Vec::new();
    let mut education = Vec::new();
    let mut certifications = Vec::new();
    let mut custom_sections: Vec<CustomSection> = Vec::new();

    // Preamble: everything before the first section heading.
    let mut cursor = 0;
    while cursor < paras.len() && !is_section_heading(&paras[cursor]) {
        cursor += 1;
    }
    let preamble_texts: Vec<String> = paras[..cursor]
        .iter()
        .map(|p| p.text.trim().to_string())
        .filter(|text| !text.is_empty())
        .collect();

    let mut pre_index = 0;
    if let Some(first) = preamble_texts.first() {
        basics.name = first.clone();
        pre_index = 1;
    }
    if pre_index < preamble_texts.len() && !looks_like_contact(&preamble_texts[pre_index]) {
        let head_line = &preamble_texts[pre_index];
        basics.headline = head_line.clone();
        let mut wrapped = head_line.split_whitespace().count() >= 6
            && head_line
                .chars()
                .last()
                .map(|c| c.is_lowercase())
                .unwrap_or(false);
        pre_index += 1;
        // A long headline can wrap over several lines in a PDF. Continue
        // while the last line reads like an unfinished sentence fragment.
        while wrapped
            && pre_index < preamble_texts.len()
            && !looks_like_contact(&preamble_texts[pre_index])
        {
            let candidate = &preamble_texts[pre_index];
            basics.headline.push(' ');
            basics.headline.push_str(candidate);
            pre_index += 1;
            wrapped = candidate.split_whitespace().count() >= 6
                && candidate
                    .chars()
                    .last()
                    .map(|c| c.is_lowercase())
                    .unwrap_or(false);
        }
    }
    let mut contact_candidates: Vec<String> = preamble_texts[pre_index..].to_vec();
    contact_candidates.extend(extra_texts);
    for candidate in &contact_candidates {
        for segment in candidate.split('|') {
            absorb_contact(segment, &mut basics);
        }
    }

    // Sections.
    while cursor < paras.len() {
        let para = &paras[cursor];
        if !is_section_heading(para) {
            cursor += 1;
            continue;
        }
        let heading_text = para.text.trim().to_string();
        let kind = classify_heading(&heading_text);

        let body_start = cursor + 1;
        let mut body_end = body_start;
        while body_end < paras.len() && !is_section_heading(&paras[body_end]) {
            body_end += 1;
        }
        let body = &paras[body_start..body_end];

        match kind {
            Some(Section::Summary) => {
                headings.summary = heading_text.clone();
                let text = join_texts(body);
                if !text.is_empty() {
                    if !summary.is_empty() {
                        summary.push(' ');
                    }
                    summary.push_str(&text);
                }
            }
            Some(Section::Skills) => {
                headings.skills = heading_text.clone();
                skills.extend(parse_skills(body));
            }
            Some(Section::Experience) => {
                headings.experience = heading_text.clone();
                experience.extend(parse_experience(body));
            }
            Some(Section::EarlierWork) => {
                headings.earlier_work = heading_text.clone();
                earlier_work.extend(parse_earlier(body));
            }
            Some(Section::Projects) => {
                headings.projects = heading_text.clone();
                projects.extend(parse_projects(body));
            }
            Some(Section::Education) => {
                headings.education = heading_text.clone();
                education.extend(parse_education(body));
            }
            Some(Section::Certifications) => {
                headings.certifications = heading_text.clone();
                certifications.extend(parse_certs(body));
            }
            None => {
                let items: Vec<String> = body
                    .iter()
                    .map(|p| p.text.trim().to_string())
                    .filter(|text| !text.is_empty())
                    .collect();
                if !heading_text.is_empty() || !items.is_empty() {
                    custom_sections.push(CustomSection {
                        id: new_id(),
                        title: heading_text.clone(),
                        items,
                    });
                }
            }
        }
        cursor = body_end;
    }

    let visible_chars: usize = paras.iter().map(|p| p.text.trim().len()).sum();
    if visible_chars == 0 {
        return Err(ImportError(format!("the {label} file has no text to import")));
    }

    let title = if basics.name.trim().is_empty() {
        "Imported resume".to_string()
    } else {
        basics.name.trim().to_string()
    };
    let mut doc = ResumeDocument::new(title);
    doc.format_version = FORMAT_VERSION;
    doc.updated_at = now_rfc3339();
    doc.basics = basics;
    doc.headings = headings;
    doc.summary = summary;
    doc.skills = skills;
    doc.experience = experience;
    doc.earlier_work = earlier_work;
    doc.projects = projects;
    doc.education = education;
    doc.certifications = certifications;
    doc.custom_sections = custom_sections;
    Ok(doc)
}

/// Tracks the remaining decompressed bytes the importer may read.
struct ReadBudget {
    remaining: u64,
}

impl ReadBudget {
    fn new() -> Self {
        Self {
            remaining: MAX_TOTAL_BYTES,
        }
    }

    fn take(&mut self, amount: u64) -> Result<(), ImportError> {
        if amount > self.remaining {
            return Err(ImportError("the DOCX file is too large to import".into()));
        }
        self.remaining -= amount;
        Ok(())
    }
}

fn read_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    index: usize,
    budget: &mut ReadBudget,
) -> Result<Vec<u8>, ImportError> {
    let mut file = archive
        .by_index(index)
        .map_err(|e| ImportError(format!("could not read a part of the DOCX file: {e}")))?;
    let name = file.name().to_string();
    let declared = file.size();
    if declared > MAX_ENTRY_BYTES {
        return Err(ImportError(format!("the DOCX part {name} is too large to import")));
    }
    budget.take(declared)?;
    let mut data = Vec::new();
    let mut limited = file.by_ref().take(MAX_ENTRY_BYTES + 1);
    limited
        .read_to_end(&mut data)
        .map_err(|e| ImportError(format!("could not read the DOCX part {name}: {e}")))?;
    if data.len() as u64 > MAX_ENTRY_BYTES {
        return Err(ImportError(format!("the DOCX part {name} is too large to import")));
    }
    if data.len() as u64 > declared {
        // The zip header understated the uncompressed size: charge the extra.
        budget.take(data.len() as u64 - declared)?;
    }
    Ok(data)
}

// ---------------------------------------------------------------------------
// WordprocessingML reading
// ---------------------------------------------------------------------------

fn attr_val<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    node.attribute((W_NS, name)).or_else(|| node.attribute(name))
}

fn parse_paragraphs(xml: &str) -> Result<Vec<Para>, ImportError> {
    let doc = XmlDoc::parse(xml)
        .map_err(|e| ImportError(format!("could not read the DOCX document text: {e}")))?;
    let mut out = Vec::new();
    for node in doc.descendants() {
        if !node.is_element() || node.tag_name().name() != "p" {
            continue;
        }
        let style = node
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "pStyle")
            .and_then(|n| attr_val(n, "val"))
            .unwrap_or("")
            .to_string();
        let style_lower = style.to_ascii_lowercase();
        let has_num = node
            .descendants()
            .any(|n| n.is_element() && n.tag_name().name() == "numPr");
        let bullet = has_num || style_lower.contains("list");
        let mut raw = String::new();
        collect_text(node, &mut raw);
        let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        out.push(Para {
            style,
            bullet,
            text,
        });
    }
    Ok(out)
}

/// Collect text inside a paragraph, skipping nested paragraphs (text boxes are
/// read as their own paragraphs).
fn collect_text(node: Node, out: &mut String) {
    for child in node.children() {
        if !child.is_element() {
            continue;
        }
        match child.tag_name().name() {
            "p" => {}
            "t" => {
                if let Some(text) = child.text() {
                    out.push_str(text);
                }
            }
            "tab" => out.push(' '),
            "br" | "cr" => out.push(' '),
            _ => collect_text(child, out),
        }
    }
}

fn is_title_style(style: &str) -> bool {
    let lower = style.to_ascii_lowercase();
    lower == "title" || lower == "subtitle"
}

/// Heading level from a paragraph style id or name: "Heading1", "Heading 2",
/// "Heading" -> 1, 1, 1. Non-heading styles -> 0.
fn style_level(style: &str) -> u8 {
    let lower = style.to_ascii_lowercase();
    if !lower.contains("heading") {
        return 0;
    }
    let digits: String = lower.chars().filter(|c| c.is_ascii_digit()).collect();
    if let Ok(level) = digits.parse::<u8>() {
        return level.max(1);
    }
    1
}

fn is_sub_heading(para: &Para) -> bool {
    !para.bullet && style_level(&para.style) >= 2
}

fn normalize_heading(text: &str) -> String {
    text.trim()
        .trim_end_matches([':', '#', '.', ' '])
        .trim_start_matches(['#', '*', ' '])
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn classify_heading(text: &str) -> Option<Section> {
    let key = normalize_heading(text);
    match key.as_str() {
        "summary" | "professional summary" | "profile" | "objective" | "about" | "about me"
        | "career summary" => Some(Section::Summary),
        "skills" | "technical skills" | "core skills" | "core competencies" | "technologies"
        | "expertise" | "key skills" => Some(Section::Skills),
        "experience" | "work experience" | "professional experience" | "employment"
        | "employment history" | "work history" | "relevant experience" => {
            Some(Section::Experience)
        }
        "earlier work" | "earlier experience" | "additional experience" | "other work"
        | "previous experience" | "additional work" => Some(Section::EarlierWork),
        "projects" | "personal projects" | "selected projects" | "open source" => {
            Some(Section::Projects)
        }
        "education" | "academics" | "academic background" => Some(Section::Education),
        "certifications" | "certificates" | "licenses" | "licenses & certifications"
        | "licenses and certifications" | "certifications & licenses"
        | "certifications and licenses" => Some(Section::Certifications),
        _ => None,
    }
}

fn is_section_heading(para: &Para) -> bool {
    if para.bullet || para.text.trim().is_empty() {
        return false;
    }
    if classify_heading(&para.text).is_some() {
        return true;
    }
    style_level(&para.style) == 1 && !is_title_style(&para.style)
}

// ---------------------------------------------------------------------------
// Header and contact details
// ---------------------------------------------------------------------------

fn looks_like_contact(text: &str) -> bool {
    for segment in text.split('|') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        if extract_email(segment).is_some()
            || looks_like_url(segment)
            || is_phone_like(segment)
        {
            return true;
        }
    }
    false
}

fn absorb_contact(segment: &str, basics: &mut Basics) {
    let segment = segment.trim();
    if segment.is_empty() {
        return;
    }
    if let Some(email) = extract_email(segment) {
        if basics.email.is_empty() {
            basics.email = email;
        }
        return;
    }
    if looks_like_url(segment) {
        if let Some(profile) = profile_from_url(segment) {
            if !basics.profiles.iter().any(|p| p.url == profile.url) {
                basics.profiles.push(profile);
            }
        } else if basics.website.is_empty() {
            basics.website = segment.to_string();
        } else if !basics.profiles.iter().any(|p| p.url == segment) {
            basics.profiles.push(Profile {
                network: "Website".into(),
                username: String::new(),
                url: segment.to_string(),
            });
        }
        return;
    }
    if is_phone_like(segment) {
        if basics.phone.is_empty() {
            basics.phone = strip_label(segment);
        }
        return;
    }
    if !basics.location.is_empty() {
        basics.location.push_str(", ");
    }
    basics.location.push_str(segment);
}

fn strip_label(text: &str) -> String {
    if let Some((label, rest)) = text.split_once(':') {
        let label = label.trim().to_ascii_lowercase();
        if matches!(label.as_str(), "phone" | "tel" | "telephone" | "mobile" | "cell") && !rest.trim().is_empty() {
            return rest.trim().to_string();
        }
    }
    text.trim().to_string()
}

fn extract_email(text: &str) -> Option<String> {
    for raw in text.split_whitespace() {
        let token = raw.trim_matches(|c: char| {
            matches!(c, '<' | '>' | '(' | ')' | ',' | ';' | '[' | ']' | '.' | ':' | '"' | '\'')
        });
        let candidate = token
            .strip_prefix("mailto:")
            .or_else(|| token.strip_prefix("MAILTO:"))
            .unwrap_or(token);
        if let Some(at) = candidate.find('@') {
            let domain = &candidate[at + 1..];
            if at > 0
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !candidate.contains('|')
            {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

pub(crate) fn looks_like_url(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty()
        || text.contains('@')
        || text.chars().any(char::is_whitespace)
        || text.len() > 200
    {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.")
    {
        return true;
    }
    let host = lower.split('/').next().unwrap_or("");
    if let Some((_, tld)) = host.rsplit_once('.') {
        return tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic());
    }
    false
}

fn profile_from_url(text: &str) -> Option<Profile> {
    const KNOWN: [(&str, &str); 6] = [
        ("github.com", "GitHub"),
        ("linkedin.com", "LinkedIn"),
        ("gitlab.com", "GitLab"),
        ("bitbucket.org", "Bitbucket"),
        ("twitter.com", "Twitter"),
        ("stackoverflow.com", "Stack Overflow"),
    ];
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    for (needle, network) in KNOWN {
        if lower.contains(needle) {
            let trimmed = text.trim_end_matches('/');
            let last = trimmed.rsplit('/').next().unwrap_or("");
            let username = if last.is_empty()
                || last.contains('.')
                || last.eq_ignore_ascii_case("github.com")
                || last.eq_ignore_ascii_case("linkedin.com")
            {
                String::new()
            } else {
                last.trim_start_matches('@').to_string()
            };
            return Some(Profile {
                network: network.to_string(),
                username,
                url: text.to_string(),
            });
        }
    }
    None
}

fn is_phone_like(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 40 {
        return false;
    }
    let digits = text.chars().filter(|c| c.is_ascii_digit()).count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    digits >= 7 && letters <= 6
}

// ---------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------

pub(crate) fn has_year(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i..i + 4].iter().all(|b| b.is_ascii_digit()) {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let after_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
            if before_ok && after_ok {
                if let Ok(s) = std::str::from_utf8(&bytes[i..i + 4]) {
                    if let Ok(year) = s.parse::<u32>() {
                        if (1900..=2100).contains(&year) {
                            return true;
                        }
                    }
                }
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    false
}

pub(crate) fn is_date_line(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 80 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if matches!(lower.as_str(), "present" | "current" | "now" | "today") {
        return true;
    }
    if !has_year(text) {
        return false;
    }
    // Drop parenthetical notes such as "(seasonal)" or "(contract)".
    // A date line contains only dates, month names and separators. This keeps
    // a sentence that happens to mention a year from being read as dates.
    const MONTHS: [&str; 16] = [
        "january", "february", "march", "april", "may", "june", "july", "august",
        "september", "october", "november", "december", "jan", "feb", "mar", "apr",
    ];
    const MONTHS_SHORT: [&str; 8] = ["jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec"];
    for raw in text.split_whitespace() {
        if raw.starts_with('(') && raw.ends_with(')') {
            continue;
        }
        let token = raw.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '(' | ')' | '[' | ']'));
        if token.is_empty() {
            continue;
        }
        let tl = token.to_ascii_lowercase();
        if matches!(
            tl.as_str(),
            "to" | "until" | "through" | "present" | "current" | "now" | "today" | "-" | "–" | "—"
        ) {
            continue;
        }
        if MONTHS.contains(&tl.as_str()) || MONTHS_SHORT.contains(&tl.as_str()) {
            continue;
        }
        let date_punctuation = |c: char| {
            c.is_ascii_digit() || matches!(c, '-' | '/' | '–' | '—' | '.' | ',' | '+')
        };
        if token.chars().all(date_punctuation) {
            continue;
        }
        return false;
    }
    true
}

fn is_current_word(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["present", "current", "today", "now"]
        .iter()
        .any(|word| lower.contains(word))
}

/// Split "2019 to 2022" or "February 2019 – January 2022" into start, end and
/// a "current" flag. A single value goes into start.
pub(crate) fn split_date_range(text: &str) -> (String, String, bool) {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    for separator in [" to ", " until ", " – ", " — ", " - ", "–", "—"] {
        if let Some(at) = lower.find(separator) {
            let left = text[..at].trim();
            let right = text[at + separator.len()..].trim();
            if !left.is_empty() && !right.is_empty() {
                return (
                    left.to_string(),
                    right.to_string(),
                    is_current_word(right),
                );
            }
        }
    }
    if matches!(
        lower.as_str(),
        "present" | "current" | "now" | "today"
    ) {
        return (String::new(), String::new(), true);
    }
    (text.to_string(), String::new(), false)
}

// ---------------------------------------------------------------------------
// Section parsing
// ---------------------------------------------------------------------------

fn join_texts(body: &[Para]) -> String {
    body.iter()
        .map(|p| p.text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn strip_bullet_marker(text: &str) -> &str {
    let text = text.trim_start();
    for marker in ["• ", "- ", "* ", "– ", "— ", "· "] {
        if let Some(rest) = text.strip_prefix(marker) {
            return rest.trim();
        }
    }
    if text == "•" || text == "-" || text == "*" {
        return "";
    }
    text
}

fn split_list(text: &str) -> Vec<String> {
    text.split([',', ';'])
        .map(|part| part.trim().trim_end_matches('.').trim())
        .filter(|part| !part.is_empty())
        .map(String::from)
        .collect()
}

fn parse_skills(body: &[Para]) -> Vec<SkillGroup> {
    let mut out = Vec::new();
    for para in body {
        let text = strip_bullet_marker(para.text.trim());
        if text.is_empty() {
            continue;
        }
        if let Some((name, rest)) = text.split_once(':') {
            let name = name.trim();
            if !name.is_empty() && name.len() <= 40 && !name.contains(',') {
                out.push(SkillGroup {
                    name: name.to_string(),
                    keywords: split_list(rest),
                });
                continue;
            }
        }
        let keywords = split_list(text);
        if keywords.len() > 1 {
            out.push(SkillGroup {
                name: String::new(),
                keywords,
            });
        } else {
            out.push(SkillGroup {
                name: String::new(),
                keywords: vec![text.to_string()],
            });
        }
    }
    out
}

#[derive(Default)]
struct ExperienceBuilder {
    heading: String,
    start: String,
    end: String,
    is_current: bool,
    summary: String,
    bullets: Vec<String>,
}

fn next_non_empty(body: &[Para], from: usize) -> Option<usize> {
    (from..body.len()).find(|&index| !body[index].text.trim().is_empty())
}

fn parse_experience(body: &[Para]) -> Vec<ExperienceEntry> {
    let mut out: Vec<ExperienceEntry> = Vec::new();
    let mut current: Option<ExperienceBuilder> = None;
    let mut index = 0;

    while index < body.len() {
        let para = &body[index];
        let text = para.text.trim();
        if text.is_empty() {
            index += 1;
            continue;
        }
        let sub = is_sub_heading(para);

        if para.bullet && !sub {
            current
                .get_or_insert_with(ExperienceBuilder::default)
                .bullets
                .push(text.to_string());
            index += 1;
            continue;
        }

        if is_date_line(text) && !sub {
            if let Some(builder) = current.as_mut() {
                if builder.start.is_empty() && builder.end.is_empty() && !builder.is_current {
                    let (start, end, is_current) = split_date_range(text);
                    builder.start = start;
                    builder.end = end;
                    builder.is_current = is_current;
                    index += 1;
                    continue;
                }
            }
            if current.is_none() {
                current = Some(ExperienceBuilder::default());
            }
            index += 1;
            continue;
        }

        // A plain line: a new heading, a summary, or a second heading line.
        if current.is_none() || sub {
            if let Some(builder) = current.take() {
                out.push(finalize_experience(builder));
            }
            current = Some(ExperienceBuilder {
                heading: text.to_string(),
                ..ExperienceBuilder::default()
            });
            index += 1;
            continue;
        }

        let builder = current.as_ref().unwrap();
        let has_dates = !builder.start.is_empty() || !builder.end.is_empty() || builder.is_current;
        if !builder.bullets.is_empty() || has_dates {
            let next_is_heading = next_non_empty(body, index + 1)
                .map(|next| is_date_line(body[next].text.trim()) || is_sub_heading(&body[next]))
                .unwrap_or(false);
            if builder.summary.is_empty() && !next_is_heading {
                current.as_mut().unwrap().summary = text.to_string();
            } else {
                let done = current.take().unwrap();
                out.push(finalize_experience(done));
                current = Some(ExperienceBuilder {
                    heading: text.to_string(),
                    ..ExperienceBuilder::default()
                });
            }
        } else {
            // Consecutive plain lines before any date or bullet: join them
            // (for example a role line followed by a company line).
            let builder = current.as_mut().unwrap();
            builder.heading.push_str(", ");
            builder.heading.push_str(text);
        }
        index += 1;
    }

    if let Some(builder) = current.take() {
        out.push(finalize_experience(builder));
    }
    out.into_iter().filter(|entry| !experience_is_empty(entry)).collect()
}

fn finalize_experience(builder: ExperienceBuilder) -> ExperienceEntry {
    let (role, company, location) = parse_job_heading(&builder.heading);
    ExperienceEntry {
        id: new_id(),
        company,
        role,
        location,
        start: builder.start,
        end: builder.end,
        is_current: builder.is_current,
        summary: builder.summary,
        bullets: builder.bullets,
    }
}

fn experience_is_empty(entry: &ExperienceEntry) -> bool {
    entry.role.trim().is_empty()
        && entry.company.trim().is_empty()
        && entry.location.trim().is_empty()
        && entry.start.trim().is_empty()
        && entry.end.trim().is_empty()
        && !entry.is_current
        && entry.summary.trim().is_empty()
        && entry.bullets.iter().all(|b| b.trim().is_empty())
}

fn parse_job_heading(heading: &str) -> (String, String, String) {
    let heading = heading.trim();
    if heading.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let lower = heading.to_ascii_lowercase();
    if let Some(at) = lower.find(" at ") {
        let role = heading[..at].trim().to_string();
        let rest = &heading[at + 4..];
        let parts: Vec<&str> = rest
            .split(", ")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let company = parts.first().map(|s| s.to_string()).unwrap_or_default();
        let location = parts.iter().skip(1).cloned().collect::<Vec<_>>().join(", ");
        return (role, company, location);
    }
    let mut parts: Vec<String> = heading
        .split(", ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(String::from)
        .collect();
    // Keep corporate suffixes such as "Inc." with the company name.
    if parts.len() >= 3 {
        let last = parts
            .last()
            .map(|part| part.trim_end_matches('.').to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            last.as_str(),
            "inc" | "llc" | "ltd" | "co" | "corp" | "plc" | "llp" | "lllp"
        ) {
            if let Some(suffix) = parts.pop() {
                if let Some(company) = parts.pop() {
                    parts.push(format!("{company}, {suffix}"));
                }
            }
        }
    }
    match parts.len() {
        0 => (String::new(), String::new(), String::new()),
        1 => (String::new(), parts[0].clone(), String::new()),
        2 => (parts[0].clone(), parts[1].clone(), String::new()),
        _ => (parts[0].clone(), parts[1].clone(), parts[2..].join(", ")),
    }
}

fn parse_earlier(body: &[Para]) -> Vec<EarlierRole> {
    let mut out = Vec::new();
    for para in body {
        let text = strip_bullet_marker(para.text.trim());
        if text.is_empty() {
            continue;
        }
        let mut parts: Vec<&str> = text
            .split(", ")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let mut dates = String::new();
        if parts.len() >= 2 {
            if let Some(last) = parts.last().copied() {
                if looks_like_dates(last) {
                    dates = parts.pop().unwrap_or("").to_string();
                }
            }
        }
        let (role, company) = match parts.len() {
            0 => continue,
            1 => (parts[0].to_string(), String::new()),
            _ => (parts[0].to_string(), parts[1..].join(", ")),
        };
        out.push(EarlierRole {
            role,
            company,
            dates,
        });
    }
    out
}

fn looks_like_dates(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 50 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    has_year(text)
        || lower.contains("present")
        || lower.contains("current")
        || lower.contains("[date")
        || (lower.contains(" to ") && text.chars().any(|c| c.is_ascii_digit()))
}

fn parse_education(body: &[Para]) -> Vec<EducationEntry> {
    let mut out = Vec::new();
    for para in body {
        let text = strip_bullet_marker(para.text.trim());
        if text.is_empty() {
            continue;
        }
        let mut entry = EducationEntry::new();
        let mut parts: Vec<&str> = text
            .split(", ")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() >= 2 {
            if let Some(last) = parts.last().copied() {
                if is_date_line(last) && last.len() <= 40 {
                    let single_year = has_year(last) && !last.to_ascii_lowercase().contains(" to ");
                    let (start, end, _) = split_date_range(last);
                    if single_year && end.is_empty() {
                        entry.end = last.to_string();
                    } else {
                        entry.start = start;
                        entry.end = end;
                    }
                    parts.pop();
                }
            }
        }
        match parts.len() {
            0 => {}
            1 => {
                let only = parts[0];
                let lower = only.to_ascii_lowercase();
                if ["school", "university", "college", "institute", "academy"]
                    .iter()
                    .any(|word| lower.contains(word))
                {
                    entry.institution = only.to_string();
                } else {
                    entry.degree = only.to_string();
                }
            }
            _ => {
                entry.degree = parts[0].to_string();
                entry.institution = parts[1..].join(", ");
            }
        }
        if !(entry.degree.is_empty()
            && entry.institution.is_empty()
            && entry.start.is_empty()
            && entry.end.is_empty())
        {
            out.push(entry);
        }
    }
    out
}

fn parse_certs(body: &[Para]) -> Vec<Certification> {
    let mut out = Vec::new();
    for para in body {
        let text = strip_bullet_marker(para.text.trim());
        if text.is_empty() {
            continue;
        }
        let parts: Vec<&str> = text
            .split(", ")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let mut cert = Certification::default();
        match parts.len() {
            0 => continue,
            1 => cert.name = parts[0].to_string(),
            2 => {
                cert.name = parts[0].to_string();
                cert.issuer = parts[1].to_string();
            }
            3 => {
                cert.name = parts[0].to_string();
                cert.issuer = parts[1].to_string();
                cert.date = parts[2].to_string();
            }
            _ => {
                cert.name = parts[0].to_string();
                cert.issuer = parts[1].to_string();
                cert.date = parts[2].to_string();
                cert.url = parts[3..].join(", ");
            }
        }
        out.push(cert);
    }
    out
}

fn parse_projects(body: &[Para]) -> Vec<ProjectEntry> {
    let mut out: Vec<ProjectEntry> = Vec::new();
    let mut current: Option<ProjectEntry> = None;
    for para in body {
        let text = para.text.trim();
        if text.is_empty() {
            continue;
        }
        let sub = is_sub_heading(para);
        if para.bullet && !sub {
            current
                .get_or_insert_with(ProjectEntry::new)
                .highlights
                .push(text.to_string());
            continue;
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("tech:") || lower.starts_with("technologies:") {
            let rest = if lower.starts_with("tech:") {
                &text[5..]
            } else {
                &text[13..]
            };
            current
                .get_or_insert_with(ProjectEntry::new)
                .tech
                .extend(split_list(rest));
            continue;
        }
        if current.is_none() || sub {
            if let Some(project) = current.take() {
                out.push(project);
            }
            current = Some(ProjectEntry {
                id: new_id(),
                name: text.to_string(),
                ..Default::default()
            });
            continue;
        }
        let project = current.as_ref().unwrap();
        if looks_like_url(text) && project.url.is_empty() {
            current.as_mut().unwrap().url = text.to_string();
        } else if project.summary.is_empty()
            && project.highlights.is_empty()
            && project.tech.is_empty()
        {
            current.as_mut().unwrap().summary = text.to_string();
        } else {
            let done = current.take().unwrap();
            out.push(done);
            current = Some(ProjectEntry {
                id: new_id(),
                name: text.to_string(),
                ..Default::default()
            });
        }
    }
    if let Some(project) = current.take() {
        out.push(project);
    }
    out.into_iter()
        .filter(|project| {
            !(project.name.trim().is_empty()
                && project.summary.trim().is_empty()
                && project.highlights.is_empty()
                && project.tech.is_empty()
                && project.url.trim().is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::docx::{job_heading, render as export_docx};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn sample_doc() -> ResumeDocument {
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
            items: vec!["Mentors new builders.".into()],
        }];
        doc
    }

    #[test]
    fn export_then_import_round_trips_the_model() {
        let original = sample_doc();
        let bytes = export_docx(&original).unwrap();
        let imported = import(&bytes).unwrap();

        assert_eq!(imported.basics.name, "Jordan Example");
        assert_eq!(imported.basics.headline, "Software Engineer | Builder");
        assert_eq!(imported.basics.email, "jordan@example.com");
        assert_eq!(imported.basics.phone, "+1 555 0101");
        assert_eq!(imported.basics.location, "Sampletown, PA 18000");
        assert_eq!(imported.basics.website, "example.dev");
        assert_eq!(imported.basics.profiles.len(), 1);
        assert_eq!(imported.basics.profiles[0].network, "GitHub");
        assert_eq!(imported.basics.profiles[0].url, "github.com/jordanexample");

        assert_eq!(imported.headings.skills, "Technical Skills");
        assert_eq!(imported.summary, "Builds small, reliable tools & tests them.");

        assert_eq!(imported.skills.len(), 2);
        assert_eq!(imported.skills[0].name, "Languages");
        assert_eq!(
            imported.skills[0].keywords,
            vec!["Rust", "TypeScript", "Go"]
        );

        assert_eq!(imported.experience.len(), 2);
        let first = &imported.experience[0];
        assert_eq!(first.role, "Independent Developer");
        assert_eq!(first.company, "Sample Works");
        assert_eq!(first.start, "2021");
        assert_eq!(first.end, "present");
        assert!(first.is_current);
        assert_eq!(first.summary, "Builds sample products.");
        assert_eq!(first.bullets.len(), 2);
        assert_eq!(first.bullets[0], "Made a demo app <with> & symbols.");
        let second = &imported.experience[1];
        assert_eq!(second.role, "Field Lead");
        assert_eq!(second.company, "Example Corp");
        assert_eq!(second.location, "Sampletown, PA");
        assert_eq!(second.start, "March 2018");
        assert_eq!(second.end, "May 2020");
        assert!(!second.is_current);
        assert_eq!(second.bullets, vec!["Led a crew of five."]);

        assert_eq!(imported.earlier_work.len(), 1);
        assert_eq!(imported.earlier_work[0].role, "Groundskeeper");
        assert_eq!(imported.earlier_work[0].company, "Sample Club");
        assert_eq!(imported.earlier_work[0].dates, "2015 to 2018");

        assert_eq!(imported.projects.len(), 1);
        assert_eq!(imported.projects[0].name, "SampleTool");
        assert_eq!(imported.projects[0].summary, "A small sample tool.");
        assert_eq!(imported.projects[0].tech, vec!["Rust", "WASM"]);
        assert_eq!(imported.projects[0].highlights, vec!["Exports documents."]);

        assert_eq!(imported.education.len(), 1);
        assert_eq!(imported.education[0].degree, "High school diploma");
        assert_eq!(imported.education[0].institution, "Sample Valley High School");
        assert_eq!(imported.education[0].end, "2014");

        assert_eq!(imported.certifications.len(), 1);
        assert_eq!(imported.certifications[0].name, "Sample Certificate");
        assert_eq!(imported.certifications[0].issuer, "Sample Institute");
        assert_eq!(imported.certifications[0].date, "2022");

        assert_eq!(imported.custom_sections.len(), 1);
        assert_eq!(imported.custom_sections[0].title, "Volunteering");
        assert_eq!(imported.custom_sections[0].items, vec!["Mentors new builders."]);
    }

    #[test]
    fn unicode_text_survives_a_round_trip() {
        let mut doc = ResumeDocument::new("Unicode");
        doc.basics.name = "José Müller".into();
        doc.basics.headline = "Developer — 构建工具".into();
        doc.summary = "Speaks Español, Deutsch & 中文.".into();
        let imported = import(&export_docx(&doc).unwrap()).unwrap();
        assert_eq!(imported.basics.name, "José Müller");
        assert_eq!(imported.basics.headline, "Developer — 构建工具");
        assert_eq!(imported.summary, "Speaks Español, Deutsch & 中文.");
    }

    fn make_docx(document_xml: &str, header_xml: Option<&str>) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("[Content_Types].xml", options).unwrap();
            zip.write_all(b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>")
                .unwrap();
            zip.start_file("word/document.xml", options).unwrap();
            zip.write_all(document_xml.as_bytes()).unwrap();
            if let Some(header) = header_xml {
                zip.start_file("word/header1.xml", options).unwrap();
                zip.write_all(header.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn contact_details_in_a_header_are_found() {
        let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Taylor Sample</w:t></w:r></w:p>
<w:p><w:r><w:t>Developer</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Experience</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Developer, Example Studio</w:t></w:r></w:p>
<w:p><w:r><w:t>2020 to present</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Built a sample app.</w:t></w:r></w:p>
</w:body></w:document>"#;
        let header = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>taylor@example.com | +1 555 0102 | example.dev | github.com/taylorsample</w:t></w:r></w:p></w:hdr>"#;
        let doc = import(&make_docx(document, Some(header))).unwrap();
        assert_eq!(doc.basics.name, "Taylor Sample");
        assert_eq!(doc.basics.headline, "Developer");
        assert_eq!(doc.basics.email, "taylor@example.com");
        assert_eq!(doc.basics.phone, "+1 555 0102");
        assert_eq!(doc.basics.website, "example.dev");
        assert_eq!(doc.basics.profiles[0].network, "GitHub");
        assert_eq!(doc.experience.len(), 1);
        assert_eq!(doc.experience[0].company, "Example Studio");
        assert_eq!(doc.experience[0].role, "Developer");
        assert!(doc.experience[0].is_current);
        assert_eq!(doc.experience[0].bullets, vec!["Built a sample app."]);
    }

    #[test]
    fn bad_input_returns_errors_not_panics() {
        assert!(import(&[]).is_err());
        assert!(import(b"this is not a zip file").is_err());
        // A zip with no word/document.xml.
        let empty_zip = make_docx("", None);
        // Empty XML string yields another error path, not a panic.
        let _ = import(&empty_zip);
        let no_doc = {
            let mut cursor = Cursor::new(Vec::new());
            {
                let mut zip = ZipWriter::new(&mut cursor);
                let options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored);
                zip.start_file("hello.txt", options).unwrap();
                zip.write_all(b"hello").unwrap();
                zip.finish().unwrap();
            }
            cursor.into_inner()
        };
        let err = import(&no_doc).unwrap_err();
        assert!(err.0.contains("word/document.xml"));
    }

    #[test]
    fn malformed_document_xml_is_refused() {
        let bad = make_docx("<w:document><w:body><w:p>", None);
        let err = import(&bad).unwrap_err();
        assert!(err.0.to_lowercase().contains("could not read"));
    }

    #[test]
    fn date_helpers() {
        assert!(is_date_line("2019 to 2022"));
        assert!(is_date_line("February 2019 to January 2022"));
        assert!(is_date_line("present"));
        assert!(!is_date_line("Independent Software Developer"));
        assert!(!is_date_line("Built a sample app in 2020 with a team of five people."));
        let (start, end, current) = split_date_range("2017 to present");
        assert_eq!((start.as_str(), end.as_str(), current), ("2017", "present", true));
        let (start, end, current) = split_date_range("February 2019 – January 2022");
        assert_eq!(
            (start.as_str(), end.as_str(), current),
            ("February 2019", "January 2022", false)
        );
    }

    #[test]
    fn job_heading_parsing() {
        assert_eq!(parse_job_heading("Developer, Example Studio"), (
            "Developer".to_string(),
            "Example Studio".to_string(),
            String::new()
        ));
        assert_eq!(parse_job_heading("Developer, Example Studio, Sampletown, PA"), (
            "Developer".to_string(),
            "Example Studio".to_string(),
            "Sampletown, PA".to_string()
        ));
        assert_eq!(parse_job_heading("Example Studio"), (
            String::new(),
            "Example Studio".to_string(),
            String::new()
        ));
        assert_eq!(job_heading("Developer", "Example Studio", ""), "Developer, Example Studio");
    }

    const SMALL_DOCUMENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:r><w:t>Sample Person</w:t></w:r></w:p>
<w:p><w:r><w:t>Built a sample app.</w:t></w:r></w:p>
</w:body></w:document>"#;

    #[test]
    fn too_many_headers_are_refused() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("word/document.xml", options).unwrap();
            zip.write_all(SMALL_DOCUMENT.as_bytes()).unwrap();
            let header = r#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>Sample</w:t></w:r></w:p></w:hdr>"#;
            for n in 1..=(MAX_HEADER_FOOTER_PARTS + 1) {
                zip.start_file(format!("word/header{n}.xml"), options)
                    .unwrap();
                zip.write_all(header.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let err = import(&bytes).unwrap_err();
        assert!(
            err.0.contains("too many headers or footers"),
            "unexpected error: {}",
            err.0
        );
    }

    #[test]
    fn oversized_total_is_refused() {
        // Each header is under the per-entry limit, but together they exceed
        // the total budget. Deflate makes the test zip small on disk and fast.
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let stored =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("word/document.xml", stored).unwrap();
            zip.write_all(SMALL_DOCUMENT.as_bytes()).unwrap();
            let deflated =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let header_size = 20 * 1024 * 1024usize;
            let chunk = vec![b' '; 64 * 1024];
            for n in 1..=3 {
                zip.start_file(format!("word/header{n}.xml"), deflated)
                    .unwrap();
                let mut left = header_size;
                while left > 0 {
                    let take = left.min(chunk.len());
                    zip.write_all(&chunk[..take]).unwrap();
                    left -= take;
                }
            }
            zip.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let err = import(&bytes).unwrap_err();
        assert!(
            err.0.contains("too large"),
            "unexpected error: {}",
            err.0
        );
    }
}
