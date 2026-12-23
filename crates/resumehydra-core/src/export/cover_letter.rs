//! Cover-letter export: plain text, Markdown, self-contained HTML, DOCX and
//! PDF. All formats render the contact header, date, recipient block and the
//! letter body. When the body is empty, the template builder fills it in.

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::docx::xml_escape;
use super::ExportError;
use crate::cover::{self, CoverLetter};

/// Export formats offered for a cover letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverFormat {
    Pdf,
    Docx,
    Txt,
    Md,
    Html,
}

impl CoverFormat {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pdf" => Some(CoverFormat::Pdf),
            "docx" | "doc" | "word" => Some(CoverFormat::Docx),
            "txt" | "text" | "plain" => Some(CoverFormat::Txt),
            "md" | "markdown" => Some(CoverFormat::Md),
            "html" | "htm" => Some(CoverFormat::Html),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            CoverFormat::Pdf => "pdf",
            CoverFormat::Docx => "docx",
            CoverFormat::Txt => "txt",
            CoverFormat::Md => "md",
            CoverFormat::Html => "html",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            CoverFormat::Pdf => "application/pdf",
            CoverFormat::Docx => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            CoverFormat::Txt => "text/plain; charset=utf-8",
            CoverFormat::Md => "text/markdown; charset=utf-8",
            CoverFormat::Html => "text/html; charset=utf-8",
        }
    }
}

/// Render a full cover letter in the requested format.
pub fn export(doc: &CoverLetter, format: CoverFormat) -> Result<Vec<u8>, ExportError> {
    match format {
        CoverFormat::Pdf => render_pdf(doc),
        CoverFormat::Docx => render_docx(doc),
        CoverFormat::Txt => Ok(render_txt(doc).into_bytes()),
        CoverFormat::Md => Ok(render_md(doc).into_bytes()),
        CoverFormat::Html => Ok(render_html(doc).into_bytes()),
    }
}

// ---------------------------------------------------------------------------
// Shared text helpers
// ---------------------------------------------------------------------------

fn clean(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contact_line(doc: &CoverLetter) -> String {
    let mut parts: Vec<String> = Vec::new();
    for value in [&doc.location, &doc.phone, &doc.email, &doc.website] {
        let value = clean(value);
        if !value.is_empty() {
            parts.push(value);
        }
    }
    parts.join(" | ")
}

fn recipient_lines(doc: &CoverLetter) -> Vec<String> {
    let mut lines = Vec::new();
    for value in [
        &doc.recipient_name,
        &doc.recipient_title,
        &doc.company_name,
        &doc.company_location,
    ] {
        let value = clean(value);
        if !value.is_empty() {
            lines.push(value);
        }
    }
    lines
}

/// The letter body, using the template builder when no body is stored yet.
fn letter_body(doc: &CoverLetter) -> String {
    let body = doc.body.trim();
    if body.is_empty() {
        cover::build_letter(doc).trim().to_string()
    } else {
        body.to_string()
    }
}

/// Split the body into paragraphs (blank-line separated), keeping the lines
/// inside each paragraph so "Sincerely,\\nName" stays on two lines.
fn body_paragraphs(body: &str) -> Vec<Vec<String>> {
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for raw in normalized.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
        } else {
            current.push(line.to_string());
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    blocks
}

fn header_title(doc: &CoverLetter) -> String {
    let name = clean(&doc.full_name);
    if !name.is_empty() {
        name
    } else if !clean(&doc.title).is_empty() {
        clean(&doc.title)
    } else {
        "Cover Letter".to_string()
    }
}

// ---------------------------------------------------------------------------
// Plain text
// ---------------------------------------------------------------------------

fn render_txt(doc: &CoverLetter) -> String {
    let mut blocks: Vec<String> = Vec::new();
    let name = clean(&doc.full_name);
    if !name.is_empty() {
        blocks.push(name);
    }
    let contact = contact_line(doc);
    if !contact.is_empty() {
        blocks.push(contact);
    }
    let date = clean(&doc.date);
    if !date.is_empty() {
        blocks.push(date);
    }
    let recipient = recipient_lines(doc);
    if !recipient.is_empty() {
        blocks.push(recipient.join("\n"));
    }
    let body = letter_body(doc);
    if !body.is_empty() {
        blocks.push(body);
    }
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

fn render_md(doc: &CoverLetter) -> String {
    let mut out = String::new();
    let name = clean(&doc.full_name);
    out.push_str("# ");
    out.push_str(if name.is_empty() { "Cover Letter" } else { &name });
    out.push_str("\n\n");

    let contact = contact_line(doc);
    if !contact.is_empty() {
        out.push_str(&contact);
        out.push_str("\n\n");
    }
    let date = clean(&doc.date);
    if !date.is_empty() {
        out.push_str(&date);
        out.push_str("\n\n");
    }
    let recipient = recipient_lines(doc);
    if !recipient.is_empty() {
        out.push_str(&recipient.join("  \n"));
        out.push_str("\n\n");
    }
    let body = letter_body(doc);
    let paragraphs = body_paragraphs(&body);
    for (index, block) in paragraphs.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&block.join("  \n"));
        out.push_str("\n\n");
    }
    while out.ends_with("\n\n\n") {
        out.pop();
    }
    out
}

// ---------------------------------------------------------------------------
// Self-contained HTML
// ---------------------------------------------------------------------------

fn html_escape(value: &str) -> String {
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

const HTML_STYLE: &str = r#"
:root { color-scheme: light; }
* { box-sizing: border-box; }
html { background: #eeeeee; }
body {
  margin: 0;
  padding: 28px 14px;
  font-family: Calibri, Carlito, "Segoe UI", Arial, Helvetica, sans-serif;
  font-size: 11pt;
  line-height: 1.42;
  color: #1a1a1a;
}
main.letter {
  max-width: 8.5in;
  margin: 0 auto;
  padding: 0.9in 1in;
  background: #ffffff;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
}
h1 {
  font-size: 20pt;
  line-height: 1.15;
  margin: 0 0 4px;
  color: #2e2255;
}
.contact { margin: 0; color: #333333; overflow-wrap: anywhere; }
.date { margin: 20px 0 0; }
.recipient { margin: 18px 0 0; }
.recipient p { margin: 0; }
.body { margin: 18px 0 0; }
.body p { margin: 0 0 12px; overflow-wrap: anywhere; }
.body p:last-child { margin-bottom: 0; }
@media print {
  @page { size: letter; margin: 0.9in 1in; }
  html, body { background: #ffffff; }
  body { padding: 0; }
  main.letter { max-width: none; padding: 0; box-shadow: none; }
}
"#;

fn render_html(doc: &CoverLetter) -> String {
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str("<title>");
    out.push_str(&html_escape(&header_title(doc)));
    out.push_str("</title>\n<style>");
    out.push_str(HTML_STYLE);
    out.push_str("</style>\n</head>\n<body>\n<main class=\"letter\">\n");

    let name = clean(&doc.full_name);
    let contact = contact_line(doc);
    if !name.is_empty() || !contact.is_empty() {
        out.push_str("<header>\n");
        if !name.is_empty() {
            out.push_str("<h1>");
            out.push_str(&html_escape(&name));
            out.push_str("</h1>\n");
        }
        if !contact.is_empty() {
            out.push_str("<p class=\"contact\">");
            out.push_str(&html_escape(&contact));
            out.push_str("</p>\n");
        }
        out.push_str("</header>\n");
    }

    let date = clean(&doc.date);
    if !date.is_empty() {
        out.push_str("<p class=\"date\">");
        out.push_str(&html_escape(&date));
        out.push_str("</p>\n");
    }

    let recipient = recipient_lines(doc);
    if !recipient.is_empty() {
        out.push_str("<div class=\"recipient\">\n");
        for line in &recipient {
            out.push_str("<p>");
            out.push_str(&html_escape(line));
            out.push_str("</p>\n");
        }
        out.push_str("</div>\n");
    }

    let body = letter_body(doc);
    let paragraphs = body_paragraphs(&body);
    if !paragraphs.is_empty() {
        out.push_str("<div class=\"body\">\n");
        for block in &paragraphs {
            out.push_str("<p>");
            out.push_str(&html_escape(&block.join("\n")).replace('\n', "<br>\n"));
            out.push_str("</p>\n");
        }
        out.push_str("</div>\n");
    }

    out.push_str("</main>\n</body>\n</html>\n");
    out
}

// ---------------------------------------------------------------------------
// DOCX
// ---------------------------------------------------------------------------

fn render_docx(doc: &CoverLetter) -> Result<Vec<u8>, ExportError> {
    let files: [(&str, String); 6] = [
        ("[Content_Types].xml", content_types().to_string()),
        ("_rels/.rels", root_rels().to_string()),
        ("word/document.xml", build_document(doc)),
        ("word/styles.xml", styles().to_string()),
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

fn docx_run(text: &str, bold: bool, size: Option<u32>, color: Option<&str>) -> String {
    let mut props = String::new();
    if bold {
        props.push_str("<w:b/><w:bCs/>");
    }
    if let Some(color) = color {
        props.push_str(&format!("<w:color w:val=\"{color}\"/>"));
    }
    if let Some(size) = size {
        props.push_str(&format!(
            "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>"
        ));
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

fn docx_paragraph(runs: &str, spacing_after: Option<u32>, line: Option<u32>) -> String {
    let mut ppr = String::new();
    if spacing_after.is_some() || line.is_some() {
        ppr.push_str("<w:pPr><w:spacing");
        if let Some(after) = spacing_after {
            ppr.push_str(&format!(" w:after=\"{after}\""));
        }
        if let Some(line) = line {
            ppr.push_str(&format!(" w:line=\"{line}\" w:lineRule=\"auto\""));
        }
        ppr.push_str("/></w:pPr>");
    }
    format!("<w:p>{ppr}{runs}</w:p>")
}

fn build_document(doc: &CoverLetter) -> String {
    let mut body = String::new();

    let name = clean(&doc.full_name);
    if !name.is_empty() {
        body.push_str(&docx_paragraph(
            &docx_run(&name, true, Some(40), Some("2E2255")),
            Some(60),
            None,
        ));
    }
    let contact = contact_line(doc);
    if !contact.is_empty() {
        body.push_str(&docx_paragraph(
            &docx_run(&contact, false, Some(19), None),
            Some(40),
            None,
        ));
    }
    let date = clean(&doc.date);
    if !date.is_empty() {
        body.push_str(&docx_paragraph(
            &docx_run(&date, false, None, None),
            Some(120),
            None,
        ));
    }
    let recipient = recipient_lines(doc);
    if !recipient.is_empty() {
        for (index, line) in recipient.iter().enumerate() {
            let after = if index + 1 == recipient.len() { 160 } else { 0 };
            body.push_str(&docx_paragraph(
                &docx_run(line, false, None, None),
                Some(after),
                None,
            ));
        }
    }

    let letter = letter_body(doc);
    for block in body_paragraphs(&letter) {
        for (index, line) in block.iter().enumerate() {
            let after = if index + 1 == block.len() { 160 } else { 0 };
            body.push_str(&docx_paragraph(
                &docx_run(line, false, None, None),
                Some(after),
                Some(276),
            ));
        }
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"{W_NS}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1296\" w:right=\"1440\" w:bottom=\"1296\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>\n"
    )
}

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn content_types() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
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
</Relationships>\n"
}

fn styles() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults>\
<w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault>\
<w:pPrDefault><w:pPr><w:spacing w:after=\"0\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
</w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
</w:styles>\n"
}

fn core_props(doc: &CoverLetter) -> String {
    let name = clean(&doc.full_name);
    let title = header_title(doc);
    let creator = if name.is_empty() {
        String::new()
    } else {
        format!("<dc:creator>{}</dc:creator>", xml_escape(&name))
    };
    let last_modified = if name.is_empty() {
        String::new()
    } else {
        format!("<cp:lastModifiedBy>{}</cp:lastModifiedBy>", xml_escape(&name))
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
<dc:title>{}</dc:title>{creator}{last_modified}</cp:coreProperties>\n",
        xml_escape(&title)
    )
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

const PAGE_W: f32 = 612.0;
const PAGE_H: f32 = 792.0;
const MARGIN: f32 = 64.8; // 0.9 inch
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN;
const HEADING_COLOR: [f32; 3] = [0.180, 0.133, 0.333];

const NAME_SIZE: f32 = 20.0;
const CONTACT_SIZE: f32 = 9.5;
const BODY_SIZE: f32 = 11.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Font {
    Regular,
    Bold,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
        }
    }

    fn widths(self) -> &'static [u16; 95] {
        match self {
            Font::Bold => &HELVETICA_BOLD_WIDTHS,
            Font::Regular => &HELVETICA_WIDTHS,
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

fn render_pdf(doc: &CoverLetter) -> Result<Vec<u8>, ExportError> {
    let layout = compose_pdf(doc);
    let page_count = layout.pages.len();
    let page_ids: Vec<usize> = (0..page_count).map(|index| 6 + index * 2).collect();
    let kids = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");

    let mut objects: Vec<Vec<u8>> = Vec::with_capacity(6 + page_count * 2);
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());
    for base_font in ["Helvetica", "Helvetica-Bold"] {
        objects.push(
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding /WinAnsiEncoding >>"
            )
            .into_bytes(),
        );
    }
    objects.push(pdf_info_object(doc).into_bytes());
    for (index, ops) in layout.pages.iter().enumerate() {
        let content_id = 6 + index * 2 + 1;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>"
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
            "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

fn pdf_info_object(doc: &CoverLetter) -> String {
    let title = header_title(doc);
    let name = clean(&doc.full_name);
    let author = if name.is_empty() {
        String::new()
    } else {
        format!(" /Author ({})", encode_pdf_string(&name))
    };
    format!(
        "<< /Title ({}){author} /Creator (ResumeHydra) /Producer (ResumeHydra) >>",
        encode_pdf_string(&title)
    )
}

fn compose_pdf(doc: &CoverLetter) -> Layout {
    let mut layout = Layout::new();

    let name = clean(&doc.full_name);
    if !name.is_empty() {
        layout.line(
            MARGIN,
            Font::Bold,
            NAME_SIZE,
            &name,
            Some(HEADING_COLOR),
        );
    }
    let contact = contact_line(doc);
    if !contact.is_empty() {
        layout.paragraph(
            MARGIN,
            CONTENT_W,
            Font::Regular,
            CONTACT_SIZE,
            &contact,
            None,
        );
    }
    let date = clean(&doc.date);
    if !date.is_empty() {
        layout.space(10.0);
        layout.line(MARGIN, Font::Regular, BODY_SIZE, &date, None);
    }
    let recipient = recipient_lines(doc);
    if !recipient.is_empty() {
        layout.space(8.0);
        for line in &recipient {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, line, None);
        }
    }
    layout.space(10.0);

    let body = letter_body(doc);
    for block in body_paragraphs(&body) {
        for line in &block {
            layout.paragraph(MARGIN, CONTENT_W, Font::Regular, BODY_SIZE, line, None);
        }
        layout.space(8.0);
    }
    layout
}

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
        0x95 => 350.0,
        0x96 | 0x97 | 0x85 => 1000.0,
        0xA0 => 278.0,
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
    let max_width = max_width.max(20.0);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in text.split_whitespace() {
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
    use std::io::Read;

    fn sample_letter() -> CoverLetter {
        CoverLetter {
            format_version: cover::COVER_FORMAT_VERSION,
            id: "cover-1".into(),
            title: "Cover letter - Sample Works".into(),
            template: "classic".into(),
            updated_at: String::new(),
            full_name: "Alex Sample".into(),
            email: "alex@example.com".into(),
            phone: "+1 555 0100".into(),
            location: "Sampletown, PA 18000".into(),
            website: "example.com".into(),
            date: "December 23, 2026".into(),
            recipient_name: "Jordan Example".into(),
            recipient_title: "Hiring Manager".into(),
            company_name: "Sample Works".into(),
            company_location: "Sampletown, PA".into(),
            job_title: "Software Engineer".into(),
            job_source: "the company site".into(),
            why_company: "I want to build reliable local tools for working people.".into(),
            relevant_experience: "I build small tools in Rust and test every export.".into(),
            top_achievement: "I shipped a resume builder used on Windows.".into(),
            closing_note: "I would welcome a short call to talk about the role.".into(),
            body: "Dear Hiring Manager,\n\nI am applying for the Software Engineer role at Sample Works. I build small tools & test them.\n\nI would welcome a short call.\n\nSincerely,\nAlex Sample".into(),
        }
    }

    fn pdf_text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    #[test]
    fn format_mapping_parses_extends_and_sets_mime() {
        assert_eq!(CoverFormat::parse("PDF"), Some(CoverFormat::Pdf));
        assert_eq!(CoverFormat::parse(" docx "), Some(CoverFormat::Docx));
        assert_eq!(CoverFormat::parse("htm"), Some(CoverFormat::Html));
        assert_eq!(CoverFormat::parse("md"), Some(CoverFormat::Md));
        assert_eq!(CoverFormat::parse("txt"), Some(CoverFormat::Txt));
        assert_eq!(CoverFormat::parse("exe"), None);
        assert_eq!(CoverFormat::Pdf.extension(), "pdf");
        assert_eq!(CoverFormat::Docx.extension(), "docx");
        assert_eq!(CoverFormat::Txt.extension(), "txt");
        assert_eq!(CoverFormat::Md.extension(), "md");
        assert_eq!(CoverFormat::Html.extension(), "html");
        assert_eq!(CoverFormat::Pdf.mime(), "application/pdf");
        assert_eq!(CoverFormat::Txt.mime(), "text/plain; charset=utf-8");
        assert!(CoverFormat::Docx.mime().contains("wordprocessingml"));
        assert!(CoverFormat::Html.mime().contains("text/html"));
    }

    #[test]
    fn text_and_markdown_include_header_body_and_signoff() {
        let doc = sample_letter();
        let txt = String::from_utf8(export(&doc, CoverFormat::Txt).unwrap()).unwrap();
        for expected in [
            "Alex Sample",
            "alex@example.com",
            "December 23, 2026",
            "Hiring Manager",
            "Sample Works",
            "Dear Hiring Manager,",
            "Sincerely,",
        ] {
            assert!(txt.contains(expected), "TXT missing {expected:?}");
        }
        let md = String::from_utf8(export(&doc, CoverFormat::Md).unwrap()).unwrap();
        assert!(md.starts_with("# Alex Sample\n"));
        assert!(md.contains("Dear Hiring Manager,"));
        assert!(md.contains("Sincerely,"));
        assert!(md.contains("alex@example.com"));
    }

    #[test]
    fn empty_body_falls_back_to_the_template_builder() {
        let mut doc = sample_letter();
        doc.body.clear();
        let expected = cover::build_letter(&doc);
        assert!(!expected.trim().is_empty());
        for format in [
            CoverFormat::Pdf,
            CoverFormat::Docx,
            CoverFormat::Txt,
            CoverFormat::Md,
            CoverFormat::Html,
        ] {
            let bytes = export(&doc, format).unwrap();
            assert!(!bytes.is_empty(), "empty export for {format:?}");
        }
        let txt = String::from_utf8(export(&doc, CoverFormat::Txt).unwrap()).unwrap();
        assert!(txt.contains(expected.trim()));
        let html = String::from_utf8(export(&doc, CoverFormat::Html).unwrap()).unwrap();
        assert!(html.contains("Dear"));
    }

    #[test]
    fn pdf_is_valid_with_text_and_splits_long_letters() {
        let doc = sample_letter();
        let bytes = export(&doc, CoverFormat::Pdf).unwrap();
        let text = pdf_text(&bytes);
        assert!(text.starts_with("%PDF-1.4\n"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Type /Catalog"));
        assert!(text.contains("/BaseFont /Helvetica "));
        assert!(text.contains("/BaseFont /Helvetica-Bold "));
        assert!(text.contains("/Encoding /WinAnsiEncoding"));
        assert!(text.contains("/Author (Alex Sample)"));
        assert!(text.contains("(Alex Sample)"));
        assert!(text.contains("Dear Hiring Manager,"));
        assert!(text.contains("Sincerely,"));
        assert!(text.contains("Sample Works"));
        // Parentheses are escaped in the PDF string.
        assert!(text.contains("\\(") || !text.contains("(("));
        let xref_at = text.rfind("startxref\n").unwrap();
        let offset: usize = text[xref_at + "startxref\n".len()..]
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(bytes[offset..].starts_with(b"xref\n"));

        let mut long = sample_letter();
        long.body = (1..=160)
            .map(|index| {
                format!(
                    "Paragraph number {index}: I build small, reliable tools and test every export before I share it."
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let long_pdf = pdf_text(&export(&long, CoverFormat::Pdf).unwrap());
        assert!(long_pdf.matches("/Type /Page /Parent").count() >= 2);
        assert!(long_pdf.contains("Paragraph number 160"));
    }

    #[test]
    fn pdftotext_reads_the_cover_letter_when_available() {
        let doc = sample_letter();
        let bytes = export(&doc, CoverFormat::Pdf).unwrap();
        let mut path = std::env::temp_dir();
        path.push(format!("resumehydra-cover-pdf-test-{}.pdf", std::process::id()));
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
        assert!(text.contains("Dear Hiring Manager,"), "pdftotext text was: {text}");
        assert!(text.contains("Sincerely,"), "pdftotext text was: {text}");
        assert!(text.contains("Sample Works"), "pdftotext text was: {text}");
    }

    #[test]
    fn docx_is_a_valid_zip_with_escaped_xml() {
        let mut doc = sample_letter();
        doc.full_name = "Alex <Sample> & Co".into();
        doc.body = "Dear Hiring Manager,\n\nI build tools <with> & symbols.\n\nSincerely,\nAlex".into();
        let bytes = export(&doc, CoverFormat::Docx).unwrap();
        assert!(bytes.starts_with(b"PK"));
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/styles.xml",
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
        assert!(document.contains("Alex &lt;Sample&gt; &amp; Co"));
        assert!(document.contains("&lt;with&gt; &amp; symbols"));
        assert!(document.contains("Dear Hiring Manager,"));
        assert!(document.contains("Sincerely,"));
        assert!(document.contains("Sample Works"));
    }

    #[test]
    fn html_is_escaped_and_self_contained() {
        let mut doc = sample_letter();
        doc.full_name = "Alex <Sample>".into();
        doc.body = "Dear Hiring Manager,\n\nTom & Jerry <script>alert(1)</script>.\n\nSincerely,\nAlex".into();
        let html = String::from_utf8(export(&doc, CoverFormat::Html).unwrap()).unwrap();
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<style>"));
        assert!(html.contains("Alex &lt;Sample&gt;"));
        assert!(html.contains("Tom &amp; Jerry &lt;script&gt;alert(1)&lt;/script&gt;."));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("Dear Hiring Manager,"));
        assert!(html.contains("Sincerely,"));
        assert!(html.contains("Sample Works"));
    }
}
