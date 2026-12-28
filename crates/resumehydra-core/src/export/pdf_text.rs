//! Unicode text support shared by the PDF exporters.
//!
//! The layout code in `pdf.rs` and `cover_letter.rs` still decides positions,
//! wrapping and page breaks. This module measures text with bundled Noto Sans
//! fonts, picks a font for each character (Latin, then Chinese/Japanese, then
//! Korean), collects the glyphs a document uses, subsets the fonts, and writes
//! a PDF with embedded Type0/CID fonts and a ToUnicode map. Text in the
//! supported scripts (accented Latin, Cyrillic, Chinese, Japanese, Korean)
//! stays readable, copyable and searchable. Characters no bundled font has
//! (for example Arabic, Hebrew, Thai, Devanagari or emoji) become `?` and are
//! recorded in `TextEngine::missing_chars` so callers can warn the user.

use std::collections::{BTreeMap, BTreeSet};

use subsetter::{subset, GlyphRemapper};
use ttf_parser::{Face, GlyphId};

use super::ExportError;

// Font slots. Latin fonts first, then CJK fallbacks used for characters the
// Latin fonts do not have.
const LATIN_REGULAR: usize = 0;
const LATIN_BOLD: usize = 1;
const LATIN_OBLIQUE: usize = 2;
const SC_REGULAR: usize = 3;
const SC_BOLD: usize = 4;
const KR_REGULAR: usize = 5;
const KR_BOLD: usize = 6;

static FONT_FILES: [&[u8]; 7] = [
    include_bytes!("../../assets/fonts/NotoSans-Regular.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-Bold.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-Italic.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-Regular.ttf"),
    include_bytes!("../../assets/fonts/NotoSansSC-Bold.ttf"),
    include_bytes!("../../assets/fonts/NotoSansKR-Regular.ttf"),
    include_bytes!("../../assets/fonts/NotoSansKR-Bold.ttf"),
];

const FONT_NAMES: [&str; 7] = [
    "NotoSans-Regular",
    "NotoSans-Bold",
    "NotoSans-Italic",
    "NotoSansSC-Regular",
    "NotoSansSC-Bold",
    "NotoSansKR-Regular",
    "NotoSansKR-Bold",
];

// Six-letter tags for the subset font names, one per slot.
const FONT_TAGS: [&str; 7] = [
    "RHAAAA", "RHAABB", "RHAACC", "RHAADD", "RHAAEE", "RHAAFF", "RHAAGG",
];

/// The three text styles the PDF layouts use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Regular,
    Bold,
    Oblique,
}

impl Style {
    // Fonts tried for each character, in order.
    fn chain(self) -> [usize; 3] {
        match self {
            Style::Regular => [LATIN_REGULAR, SC_REGULAR, KR_REGULAR],
            Style::Bold => [LATIN_BOLD, SC_BOLD, KR_BOLD],
            Style::Oblique => [LATIN_OBLIQUE, SC_REGULAR, KR_REGULAR],
        }
    }

}

/// Text measuring, glyph collection and font selection for one PDF document.
pub struct TextEngine {
    faces: Vec<Face<'static>>,
    used: Vec<BTreeMap<u16, char>>,
    missing: BTreeSet<char>,
}

fn spacing(ch: char) -> char {
    match ch {
        '\t' | '\n' | '\r' => ' ',
        _ => ch,
    }
}

impl TextEngine {
    pub fn new() -> Self {
        let faces = FONT_FILES
            .iter()
            .map(|data| Face::parse(data, 0).expect("bundled PDF font must be valid"))
            .collect();
        Self {
            faces,
            used: vec![BTreeMap::new(); FONT_FILES.len()],
            missing: BTreeSet::new(),
        }
    }

    // Find the font and glyph for a character. Characters missing from every
    // bundled font fall back to a plain question mark.
    fn lookup(&self, ch: char, style: Style) -> (usize, u16, char) {
        for index in style.chain() {
            if let Some(gid) = self.faces[index].glyph_index(ch) {
                return (index, gid.0, ch);
            }
        }
        let fallback = self.faces[LATIN_REGULAR]
            .glyph_index('?')
            .map(|gid| gid.0)
            .unwrap_or(0);
        (LATIN_REGULAR, fallback, '?')
    }

    fn width_units(&self, index: usize, gid: u16) -> f32 {
        let face = &self.faces[index];
        let upem = face.units_per_em() as f32;
        let advance = face.glyph_hor_advance(GlyphId(gid)).unwrap_or(0) as f32;
        if upem > 0.0 {
            advance * 1000.0 / upem
        } else {
            556.0
        }
    }

    /// Width of one character in 1/1000 em.
    pub fn char_width_units(&self, ch: char, style: Style) -> f32 {
        let (index, gid, _) = self.lookup(spacing(ch), style);
        self.width_units(index, gid)
    }

    /// Width of a string in points at the given font size.
    pub fn text_width(&self, text: &str, style: Style, size: f32) -> f32 {
        let units: f32 = text
            .chars()
            .map(|ch| self.char_width_units(ch, style))
            .sum();
        units * size / 1000.0
    }

    /// Split text into runs of glyph IDs for the PDF fonts it needs. Each run
    /// is `(font index, hex glyph IDs)`. Also records the glyphs used so the
    /// fonts can be subset before writing.
    pub fn encode(&mut self, text: &str, style: Style) -> Vec<(usize, String)> {
        let mut runs: Vec<(usize, String)> = Vec::new();
        for ch in text.chars() {
            let original = spacing(ch);
            let (index, gid, shown) = self.lookup(original, style);
            if shown == '?' && original != '?' {
                self.missing.insert(original);
            }
            self.used[index].entry(gid).or_insert(shown);
            match runs.last_mut() {
                Some((last, hex)) if *last == index => {
                    hex.push_str(&format!("{gid:04X}"));
                }
                _ => runs.push((index, format!("{gid:04X}"))),
            }
        }
        runs
    }

    /// Characters that have no glyph in any bundled font, in sorted order.
    pub fn missing_chars(&self) -> Vec<char> {
        self.missing.iter().copied().collect()
    }
}

/// Document metadata written to the PDF information dictionary.
pub struct PdfInfo {
    pub title: String,
    pub author: String,
}

struct Builder {
    objects: Vec<Option<Vec<u8>>>,
}

impl Builder {
    fn new() -> Self {
        Self { objects: Vec::new() }
    }

    // IDs are 1-based, as in PDF.
    fn reserve(&mut self) -> usize {
        self.objects.push(None);
        self.objects.len()
    }

    fn add(&mut self, data: Vec<u8>) -> usize {
        let id = self.reserve();
        self.set(id, data);
        id
    }

    fn set(&mut self, id: usize, data: Vec<u8>) {
        self.objects[id - 1] = Some(data);
    }

    fn finish(self, root: usize, info: usize) -> Result<Vec<u8>, ExportError> {
        let mut out = b"%PDF-1.4\n%ResumeHydra\n".to_vec();
        let mut offsets: Vec<usize> = Vec::with_capacity(self.objects.len());
        for (index, object) in self.objects.into_iter().enumerate() {
            let object =
                object.ok_or_else(|| ExportError("PDF writer left an object empty".into()))?;
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(&object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {root} 0 R /Info {info} 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
                offsets.len() + 1
            )
            .as_bytes(),
        );
        Ok(out)
    }
}

fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn stream_object(data: &[u8], length1: Option<usize>) -> Vec<u8> {
    let extra = match length1 {
        Some(length) => format!(" /Length1 {length}"),
        None => String::new(),
    };
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(format!("<< /Length {}{extra} >>\nstream\n", data.len()).as_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

fn utf16_hex(text: &str) -> String {
    let mut out = String::new();
    for unit in text.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out
}

fn to_unicode_cmap(glyphs: &BTreeMap<u16, char>) -> String {
    let entries: Vec<String> = glyphs
        .iter()
        .map(|(cid, ch)| format!("<{cid:04X}> <{}>", utf16_hex(&ch.to_string())))
        .collect();
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for chunk in entries.chunks(100) {
        cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for entry in chunk {
            cmap.push_str(entry);
            cmap.push('\n');
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str(
        "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    );
    cmap
}

// Embed one used font as a subset and return the object ID of its Type0 font.
fn embed_font(
    builder: &mut Builder,
    index: usize,
    glyphs: &BTreeMap<u16, char>,
) -> Result<usize, ExportError> {
    let data = FONT_FILES[index];
    let face = Face::parse(data, 0)
        .map_err(|e| ExportError(format!("cannot read the bundled PDF font: {e}")))?;
    let upem = face.units_per_em() as f32;
    let scale = |value: f32| value * 1000.0 / upem;

    let old_gids: Vec<u16> = glyphs.keys().copied().collect();
    let remapper = GlyphRemapper::new_from_glyphs_sorted(&old_gids);
    let font_bytes = subset(data, 0, &remapper)
        .map_err(|e| ExportError(format!("cannot subset the bundled PDF font: {e}")))?;

    let base_name = format!("{}+{}", FONT_TAGS[index], FONT_NAMES[index]);

    // Text in the content streams uses the font's own glyph IDs as CIDs. The
    // subset renumbers its glyphs, so map each used CID to its subset glyph.
    let max_gid = old_gids.iter().copied().max().unwrap_or(0) as usize;
    let mut cid_to_gid = vec![0u8; (max_gid + 1) * 2];
    for old in &old_gids {
        let new = remapper.get(*old).unwrap_or(0);
        let at = (*old as usize) * 2;
        cid_to_gid[at] = (new >> 8) as u8;
        cid_to_gid[at + 1] = (new & 0xFF) as u8;
    }
    let cid_map_id = builder.add(stream_object(&cid_to_gid, None));

    // Widths are keyed by the CID (the original glyph ID).
    let mut widths: Vec<String> = Vec::with_capacity(old_gids.len());
    for old in &old_gids {
        let advance = face.glyph_hor_advance(GlyphId(*old)).unwrap_or(0) as f32;
        widths.push(format!("{} [{}]", old, (advance * 1000.0 / upem).round() as u32));
    }
    let w_array = widths.join(" ");

    let bbox = face.global_bounding_box();
    let ascent = scale(face.ascender() as f32);
    let descent = scale(face.descender() as f32);
    let cap_height = scale(face.capital_height().unwrap_or(face.ascender()) as f32);
    let italic_angle = face.italic_angle();
    let font_weight = if FONT_NAMES[index].contains("Bold") { 700 } else { 400 };
    let stem_v = if font_weight == 700 { 120 } else { 80 };
    let flags = 32; // nonsymbolic

    let font_file_id = builder.add(stream_object(&font_bytes, Some(font_bytes.len())));

    let descriptor_id = builder.add(
        format!(
            "<< /Type /FontDescriptor /FontName /{base_name} /Flags {flags} \
             /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} \
             /CapHeight {} /StemV {stem_v} /FontFile2 {font_file_id} 0 R >>",
            number(scale(bbox.x_min as f32)),
            number(scale(bbox.y_min as f32)),
            number(scale(bbox.x_max as f32)),
            number(scale(bbox.y_max as f32)),
            number(italic_angle),
            number(ascent),
            number(descent),
            number(cap_height),
        )
        .into_bytes(),
    );

    let cid_id = builder.add(
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{base_name} \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor {descriptor_id} 0 R /CIDToGIDMap {cid_map_id} 0 R /DW 1000 /W [{w_array}] >>"
        )
        .into_bytes(),
    );

    let cmap = to_unicode_cmap(glyphs);
    let to_unicode_id = builder.add(stream_object(cmap.as_bytes(), None));

    let type0_id = builder.reserve();
    builder.set(
        type0_id,
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{base_name} /Encoding /Identity-H \
             /DescendantFonts [{cid_id} 0 R] /ToUnicode {to_unicode_id} 0 R >>"
        )
        .into_bytes(),
    );
    Ok(type0_id)
}

// PDF text string: a readable literal for printable ASCII text, otherwise
// UTF-16BE with a byte-order mark so any other characters (accented letters,
// typographic quotes, dashes and non-Latin names) stay intact in the metadata.
// PDF text strings use PDFDocEncoding, not WinAnsi, so non-ASCII bytes must not
// be written as literal escapes.
fn pdf_text_string(text: &str) -> String {
    if text.chars().all(|ch| matches!(ch, ' '..='~')) {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('(');
        for ch in text.chars() {
            match ch {
                '(' => out.push_str("\\("),
                ')' => out.push_str("\\)"),
                '\\' => out.push_str("\\\\"),
                _ => out.push(ch),
            }
        }
        out.push(')');
        out
    } else {
        format!("<FEFF{}>", utf16_hex(text))
    }
}

fn info_object(info: &PdfInfo) -> Vec<u8> {
    let mut out = String::from("<< ");
    out.push_str(&format!("/Title {}", pdf_text_string(&info.title)));
    if !info.author.is_empty() {
        out.push_str(&format!(" /Author {}", pdf_text_string(&info.author)));
    }
    out.push_str(" /Creator (ResumeHydra) /Producer (ResumeHydra) >>");
    out.into_bytes()
}

/// Write a complete PDF from page content streams made by a layout engine.
///
/// `pages` holds the content stream text for each page (the same strings the
/// layout code built before). Fonts used by `engine` are subset and embedded.
pub fn write_pdf(
    pages: &[String],
    engine: &TextEngine,
    page_w: f32,
    page_h: f32,
    info: &PdfInfo,
) -> Result<Vec<u8>, ExportError> {
    let mut builder = Builder::new();
    let catalog_id = builder.reserve();
    let pages_id = builder.reserve();

    let mut font_resources = String::new();
    for (index, glyphs) in engine.used.iter().enumerate() {
        if glyphs.is_empty() {
            continue;
        }
        let font_id = embed_font(&mut builder, index, glyphs)?;
        font_resources.push_str(&format!("/F{} {} 0 R ", index + 1, font_id));
    }

    let info_id = builder.add(info_object(info));

    let page_count = pages.len().max(1);
    let mut page_ids: Vec<usize> = Vec::with_capacity(page_count);
    for index in 0..page_count {
        let ops = pages.get(index).map(String::as_str).unwrap_or("");
        let page_id = builder.reserve();
        let content_id = builder.reserve();
        let content: &[u8] = if ops.is_empty() { b"\n" } else { ops.as_bytes() };
        builder.set(content_id, stream_object(content, None));
        builder.set(
            page_id,
            format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {} {}] \
                 /Resources << /Font << {font_resources}>> >> /Contents {content_id} 0 R >>",
                number(page_w),
                number(page_h)
            )
            .into_bytes(),
        );
        page_ids.push(page_id);
    }
    let kids = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    builder.set(
        pages_id,
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", page_ids.len()).into_bytes(),
    );
    builder.set(
        catalog_id,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes(),
    );

    builder.finish(catalog_id, info_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_cover_latin_cjk_and_cyrillic() {
        let mut engine = TextEngine::new();
        let styles = [Style::Regular, Style::Bold, Style::Oblique];
        for style in styles {
            for ch in ['A', 'é', 'ü', 'Д', 'Ж', '李', '华', '山', '田', 'あ', '한'] {
                let (_, gid, shown) = engine.lookup(ch, style);
                assert_eq!(shown, ch, "font missed {ch:?} in {style:?}");
                assert_ne!(gid, 0, "font has no glyph for {ch:?}");
            }
            // Latin letters use the Latin font; CJK uses a CJK fallback.
            assert_eq!(engine.lookup('A', style).0, style.chain()[0]);
            assert_ne!(engine.lookup('李', style).0, style.chain()[0]);
            assert_ne!(engine.lookup('한', style).0, style.chain()[0]);
        }
        assert!(engine.text_width("Hello", Style::Regular, 10.0) > 0.0);
        assert!(engine.text_width("李华", Style::Regular, 10.0) > 0.0);
        let _ = engine.encode("Mixed José Дмитрий 李华 한글", Style::Regular);
        assert!(!engine.used[LATIN_REGULAR].is_empty());
        assert!(!engine.used[SC_REGULAR].is_empty());
        assert!(!engine.used[KR_REGULAR].is_empty());
    }

    #[test]
    fn missing_chars_are_recorded_and_supported_text_is_clean() {
        let mut engine = TextEngine::new();
        let _ = engine.encode("Hello 😀 مرحبا", Style::Regular);
        let missing = engine.missing_chars();
        assert!(missing.contains(&'😀'), "emoji not recorded: {missing:?}");
        assert!(missing.contains(&'م'), "Arabic not recorded: {missing:?}");
        let mut sorted = missing.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(missing, sorted, "missing chars must be sorted and unique");

        let mut clean = TextEngine::new();
        let _ = clean.encode("Mixed José Дмитрий 李华 한글 ?", Style::Regular);
        assert!(
            clean.missing_chars().is_empty(),
            "supported text and a real ? must not warn: {:?}",
            clean.missing_chars()
        );
    }

    #[test]
    fn metadata_keeps_non_latin_text() {
        assert_eq!(pdf_text_string("Alex Sample"), "(Alex Sample)");
        assert_eq!(pdf_text_string("A (B)"), "(A \\(B\\))");
        let encoded = pdf_text_string("李华");
        assert!(encoded.starts_with("<FEFF"));
        assert!(encoded.contains("674E"));
        assert!(encoded.contains("534E"));
    }

    #[test]
    fn metadata_uses_utf16_for_non_ascii_text() {
        // Curly apostrophe and em dash are not PDFDocEncoding, so they must not
        // be written as WinAnsi literal escapes (0x92 reads as a trademark sign).
        let name = pdf_text_string("O’Brien");
        assert!(name.starts_with("<FEFF"));
        assert!(name.ends_with('>'));
        assert!(name.contains("004F"), "missing O: {name}");
        assert!(name.contains("2019"), "missing curly apostrophe: {name}");
        assert!(name.contains("0042"), "missing B: {name}");
        assert!(!name.contains("\\222"));

        assert_eq!(pdf_text_string("—"), "<FEFF2014>");
        assert_eq!(pdf_text_string("é"), "<FEFF00E9>");
        assert_eq!(pdf_text_string("Alex Sample"), "(Alex Sample)");

        let info = info_object(&PdfInfo {
            title: "O’Brien — Résumé".to_string(),
            author: "Alex Sample".to_string(),
        });
        let info = String::from_utf8(info).expect("info object must be UTF-8");
        assert!(info.contains("/Title <FEFF"), "title not UTF-16BE: {info}");
        assert!(info.contains("/Author (Alex Sample)"), "author not literal: {info}");
        assert!(!info.contains("\\222"));
    }
}
