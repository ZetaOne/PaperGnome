//! Offline metadata from documents: PDF, EPUB, MOBI/AZW/AZW3, FB2 and DjVu.
//! Also decides whether an item is a paper or a book.

use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use lopdf::{Document, Object};
use regex::Regex;

static DOI_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(10\.\d{4,9}/[^\s"'<>{}\[\]]+)"#).unwrap());
static ARXIV_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)arXiv:\s?(\d{4}\.\d{4,5})(v\d+)?").unwrap());
static ARXIV_FILENAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4}\.\d{4,5})(v\d+)?$").unwrap());
static ISBN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)ISBN(?:-1[03])?[:\s]*((?:97[89][\s-]?)?(?:\d[\s-]?){9}[\dX])\b").unwrap());
static YEAR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(1[5-9]\d\d|20\d\d)\b").unwrap());
static BAD_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(untitled|microsoft word|title|document\d*|paper|pdf|slide|\d+)\b|\.(docx?|tex|dvi|pdf)$")
        .unwrap()
});
static AUTHOR_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r";|\band\b|&").unwrap());

/// Skip PDF text extraction for very large files (scans).
const MAX_TEXT_BYTES: u64 = 80 * 1024 * 1024;
/// PDFs at least this long without a DOI are treated as books.
const BOOK_MIN_PAGES: usize = 120;

pub const FORMATS: &[&str] = &["pdf", "epub", "mobi", "azw", "azw3", "djvu", "djv", "fb2"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Paper,
    Book,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Paper => "paper",
            Kind::Book => "book",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Extracted {
    pub kind: Kind,
    pub format: String,
    pub title: String,
    pub authors: Vec<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<i64>,
    pub pages: Option<i64>,
}

/// Lower-case extension if it is a format we index.
pub fn format_of(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    FORMATS.contains(&ext.as_str()).then(|| if ext == "djv" { "djvu".into() } else { ext })
}

pub fn clean_doi(raw: &str) -> String {
    raw.trim_end_matches(['.', ',', ';', ':', ')', ']', '}']).to_lowercase()
}

pub fn find_doi(text: &str) -> Option<String> {
    DOI_RE.captures(text).map(|c| clean_doi(&c[1]))
}

pub fn find_arxiv(text: &str) -> Option<String> {
    ARXIV_RE.captures(text).map(|c| c[1].to_string())
}

/// Normalise and checksum-validate an ISBN-10 or ISBN-13; returns digits only.
pub fn normalize_isbn(raw: &str) -> Option<String> {
    let s: String = raw.chars().filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x').collect::<String>().to_uppercase();
    let d: Vec<u32> = s.chars().map(|c| if c == 'X' { 10 } else { c.to_digit(10).unwrap() }).collect();
    let ok = match d.len() {
        10 => d.iter().enumerate().map(|(i, v)| (10 - i as u32) * v).sum::<u32>() % 11 == 0
            && !d[..9].contains(&10),
        13 => !d.contains(&10)
            && d.iter().enumerate().map(|(i, v)| if i % 2 == 0 { *v } else { 3 * v }).sum::<u32>() % 10 == 0,
        _ => false,
    };
    ok.then_some(s)
}

pub fn find_isbn(text: &str) -> Option<String> {
    ISBN_RE.captures_iter(text).find_map(|c| normalize_isbn(&c[1]))
}

fn find_year(text: &str) -> Option<i64> {
    YEAR_RE.captures(text).and_then(|c| c[1].parse().ok())
}

fn split_authors(s: &str) -> Vec<String> {
    AUTHOR_SPLIT_RE
        .split(s)
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .take(50)
        .collect()
}

fn title_from_filename(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let t = stem.replace(['_', '-'], " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { path.to_string_lossy().to_string() } else { t }
}

fn good_title(t: &str) -> bool {
    t.chars().count() > 3 && !BAD_TITLE_RE.is_match(t)
}

// ---- PDF -------------------------------------------------------------------

/// PDF text strings are either UTF-16BE with a BOM or (roughly) Latin-1.
fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        s.to_string()
    } else {
        bytes.iter().map(|&b| b as char).collect()
    }
}

fn info_string(doc: &Document, key: &[u8]) -> Option<String> {
    let info = doc.trailer.get(b"Info").ok()?;
    let info = match info {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    match info.as_dict().ok()?.get(key).ok()? {
        Object::String(bytes, _) => {
            let s = decode_pdf_string(bytes).trim().trim_matches('\0').to_string();
            (!s.is_empty()).then_some(s)
        }
        _ => None,
    }
}

fn from_pdf(path: &Path, out: &mut Extracted) -> Option<()> {
    let doc = Document::load(path).ok()?;
    if let Some(t) = info_string(&doc, b"Title").filter(|t| t.chars().count() > 8 && good_title(t)) {
        out.title = t;
    }
    if let Some(a) = info_string(&doc, b"Author") {
        out.authors = split_authors(&a);
    }
    let pages = doc.get_pages().len();
    out.pages = Some(pages as i64);
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let mut text = String::new();
    for key in [&b"doi"[..], b"DOI", b"prism:doi"] {
        if let Some(d) = info_string(&doc, key) {
            text.push_str(&d);
            text.push('\n');
        }
    }
    if size <= MAX_TEXT_BYTES {
        if let Ok(t) = doc.extract_text(&[1, 2]) {
            text.push_str(&t);
        }
    }
    out.doi = find_doi(&text);
    if out.arxiv_id.is_none() {
        out.arxiv_id = find_arxiv(&text);
    }
    // Books keep the ISBN on the copyright page, a few pages in.
    if out.doi.is_none() && pages >= 40 && size <= MAX_TEXT_BYTES {
        let more: Vec<u32> = (3..=10.min(pages as u32)).collect();
        if let Ok(t) = doc.extract_text(&more) {
            text.push_str(&t);
        }
    }
    out.isbn = find_isbn(&text);
    let looks_like_book = out.isbn.is_some() || pages >= BOOK_MIN_PAGES;
    out.kind = if out.doi.is_none() && out.arxiv_id.is_none() && looks_like_book { Kind::Book } else { Kind::Paper };
    Some(())
}

// ---- EPUB ------------------------------------------------------------------

fn zip_text(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

/// Apply Dublin Core-style fields (shared by EPUB and FB2 parsing).
fn apply_identifier(out: &mut Extracted, id: &str) {
    let lower = id.to_lowercase();
    if out.isbn.is_none() && (lower.contains("isbn") || id.chars().filter(|c| c.is_ascii_digit()).count() >= 10) {
        let digits = lower.trim_start_matches("urn:").trim_start_matches("isbn:").trim();
        out.isbn = normalize_isbn(digits);
    }
    if out.doi.is_none() {
        out.doi = find_doi(id);
    }
}

fn from_epub(path: &Path, out: &mut Extracted) -> Option<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let container = zip_text(&mut zip, "META-INF/container.xml")?;
    let doc = roxmltree::Document::parse(&container).ok()?;
    let opf_path = doc
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")?
        .attribute("full-path")?
        .to_string();
    let opf = zip_text(&mut zip, &opf_path)?;
    let doc = roxmltree::Document::parse_with_options(
        &opf,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .ok()?;
    let meta = doc.descendants().find(|n| n.tag_name().name() == "metadata")?;
    for n in meta.children().filter(|n| n.is_element()) {
        let text = n.text().unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        match n.tag_name().name() {
            "title" if out.title.is_empty() && good_title(text) => out.title = text.to_string(),
            "creator" => out.authors.push(text.to_string()),
            "publisher" if out.publisher.is_none() => out.publisher = Some(text.to_string()),
            "date" if out.year.is_none() => out.year = find_year(text),
            "identifier" => apply_identifier(out, text),
            _ => {}
        }
    }
    Some(())
}

// ---- FB2 -------------------------------------------------------------------

fn find<'a, 'i>(parent: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    parent.descendants().find(|n| n.tag_name().name() == name)
}

fn from_fb2(path: &Path, out: &mut Extracted) -> Option<()> {
    let xml = std::fs::read_to_string(path).ok()?;
    let doc = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .ok()?;
    let root = doc.root_element();
    let title_info = find(root, "title-info")?;
    if let Some(t) = find(title_info, "book-title").and_then(|n| n.text()) {
        out.title = t.trim().to_string();
    }
    for a in title_info.children().filter(|n| n.tag_name().name() == "author") {
        let part = |name: &str| find(a, name).and_then(|n| n.text()).unwrap_or("").trim().to_string();
        let name = [part("first-name"), part("middle-name"), part("last-name")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !name.is_empty() {
            out.authors.push(name);
        }
    }
    if let Some(publish) = find(root, "publish-info") {
        out.publisher = find(publish, "publisher").and_then(|n| n.text()).map(|s| s.trim().to_string());
        out.year = find(publish, "year").and_then(|n| n.text()).and_then(find_year);
        if let Some(i) = find(publish, "isbn").and_then(|n| n.text()) {
            out.isbn = normalize_isbn(i);
        }
    }
    if out.year.is_none() {
        out.year = find(title_info, "date").and_then(|n| n.text()).and_then(find_year);
    }
    Some(())
}

// ---- MOBI / AZW / AZW3 -------------------------------------------------------

fn be32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// Read the PalmDB/MOBI header and its EXTH metadata records.
fn from_mobi(path: &Path, out: &mut Extracted) -> Option<()> {
    let mut head = vec![0u8; 256 * 1024];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let b = &head[..n];
    if b.get(60..68)? != b"BOOKMOBI" {
        return None;
    }
    let rec0 = be32(b, 78)?;
    if b.get(rec0 + 16..rec0 + 20)? != b"MOBI" {
        return None;
    }
    let mobi_len = be32(b, rec0 + 20)?;
    let utf8 = be32(b, rec0 + 28)? == 65001;
    let decode = |bytes: &[u8]| -> String {
        if utf8 { String::from_utf8_lossy(bytes).to_string() } else { bytes.iter().map(|&c| c as char).collect() }
    };
    let name_off = be32(b, rec0 + 84)?;
    let name_len = be32(b, rec0 + 88)?;
    if let Some(name) = b.get(rec0 + name_off..rec0 + name_off + name_len) {
        let t = decode(name).trim().to_string();
        if good_title(&t) {
            out.title = t;
        }
    }
    let has_exth = be32(b, rec0 + 128).is_some_and(|f| f & 0x40 != 0);
    let exth = rec0 + 16 + mobi_len;
    if has_exth && b.get(exth..exth + 4) == Some(b"EXTH") {
        let count = be32(b, exth + 8)?;
        let mut at = exth + 12;
        for _ in 0..count.min(500) {
            let (kind, len) = (be32(b, at)?, be32(b, at + 4)?);
            if len < 8 {
                break;
            }
            let data = decode(b.get(at + 8..at + len)?).trim().to_string();
            match kind {
                100 if !data.is_empty() => out.authors.push(data),
                101 => out.publisher = Some(data),
                104 => out.isbn = normalize_isbn(&data).or(out.isbn.take()),
                106 => out.year = find_year(&data),
                503 if good_title(&data) => out.title = data,
                _ => {}
            }
            at += len;
        }
    }
    Some(())
}

// ---- entry point -------------------------------------------------------------

pub fn extract(path: &Path) -> Extracted {
    let format = format_of(path).unwrap_or_else(|| "pdf".into());
    let mut out = Extracted { format: format.clone(), ..Default::default() };
    if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) {
        if let Some(c) = ARXIV_FILENAME_RE.captures(&stem) {
            out.arxiv_id = Some(c[1].to_string());
        }
    }
    // Parsers can panic on malformed files; treat that like an unreadable file.
    let parsed = std::panic::catch_unwind(|| {
        let mut tmp = out.clone();
        let ok = match format.as_str() {
            "pdf" => from_pdf(path, &mut tmp),
            "epub" => from_epub(path, &mut tmp),
            "fb2" => from_fb2(path, &mut tmp),
            "mobi" | "azw" | "azw3" => from_mobi(path, &mut tmp),
            _ => None, // djvu: no cheap metadata; filename title only
        };
        ok.map(|_| tmp)
    });
    if let Ok(Some(found)) = parsed {
        out = found;
    }
    if format != "pdf" {
        // E-book formats are books unless they carry a DOI.
        out.kind = if out.doi.is_some() { Kind::Paper } else { Kind::Book };
    }
    out.authors.dedup();
    if out.title.is_empty() {
        out.title = title_from_filename(path);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn identifiers() {
        assert_eq!(find_doi("see https://doi.org/10.1038/S41586-021-03819-2)."), Some("10.1038/s41586-021-03819-2".into()));
        assert_eq!(find_arxiv("arXiv:1706.03762v5 [cs.CL]"), Some("1706.03762".into()));
        assert_eq!(find_doi("no identifiers here"), None);
        assert_eq!(find_isbn("ISBN 978-0-262-03384-8 (hardcover)"), Some("9780262033848".into()));
        assert_eq!(find_isbn("ISBN-10: 0-306-40615-2"), Some("0306406152".into()));
        assert_eq!(find_isbn("ISBN 978-0-262-03384-9"), None); // bad checksum
    }

    #[test]
    fn filename_fallback() {
        let e = extract(Path::new("/nonexistent/graph_neural-networks.pdf"));
        assert_eq!((e.title.as_str(), e.kind), ("graph neural networks", Kind::Paper));
        let e = extract(Path::new("/nonexistent/2101.00001v2.pdf"));
        assert_eq!(e.arxiv_id.as_deref(), Some("2101.00001"));
        let e = extract(Path::new("/nonexistent/Some Book.djvu"));
        assert_eq!((e.kind, e.format.as_str()), (Kind::Book, "djvu"));
    }

    #[test]
    fn utf16_strings() {
        let mut b = vec![0xFE, 0xFF];
        for u in "Ünïcode".encode_utf16() {
            b.extend(u.to_be_bytes());
        }
        assert_eq!(decode_pdf_string(&b), "Ünïcode");
    }

    pub fn epub_bytes(title: &str, author: &str, isbn: &str) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("mimetype", opts).unwrap();
            z.write_all(b"application/epub+zip").unwrap();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
            z.start_file("OEBPS/content.opf", opts).unwrap();
            write!(z, r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:identifier>urn:isbn:{isbn}</dc:identifier><dc:publisher>MIT Press</dc:publisher><dc:date>2016-11-18</dc:date></metadata></package>"#).unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn epub_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("dl.epub");
        std::fs::write(&p, epub_bytes("Deep Learning", "Ian Goodfellow", "9780262035613")).unwrap();
        let e = extract(&p);
        assert_eq!(e.title, "Deep Learning");
        assert_eq!(e.authors, vec!["Ian Goodfellow"]);
        assert_eq!(e.isbn.as_deref(), Some("9780262035613"));
        assert_eq!(e.publisher.as_deref(), Some("MIT Press"));
        assert_eq!((e.year, e.kind), (Some(2016), Kind::Book));
    }

    #[test]
    fn fb2_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("b.fb2");
        std::fs::write(&p, r#"<?xml version="1.0" encoding="utf-8"?><FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><description><title-info><author><first-name>Lev</first-name><last-name>Tolstoy</last-name></author><book-title>War and Peace</book-title></title-info><publish-info><publisher>Penguin</publisher><year>2007</year><isbn>978-0-14-303999-0</isbn></publish-info></description><body/></FictionBook>"#).unwrap();
        let e = extract(&p);
        assert_eq!((e.title.as_str(), e.authors.clone()), ("War and Peace", vec!["Lev Tolstoy".to_string()]));
        assert_eq!((e.year, e.isbn.as_deref()), (Some(2007), Some("9780143039990")));
    }
}

/// Up to `max_chars` of a document's opening text, for AI assistants deciding what a file is.
/// Uses `pdftotext` when installed (better spacing), otherwise lopdf. PDFs only.
pub fn first_page_text(path: &Path, max_chars: usize) -> Option<String> {
    if format_of(path).as_deref() != Some("pdf") {
        return None;
    }
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max_chars).collect::<String>();
    if let Ok(out) = std::process::Command::new("pdftotext")
        .args(["-l", "2", "-q"])
        .arg(path)
        .arg("-")
        .output()
    {
        if out.status.success() {
            let t = squash(&String::from_utf8_lossy(&out.stdout));
            if t.len() > 40 {
                return Some(t);
            }
        }
    }
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX) > MAX_TEXT_BYTES {
        return None;
    }
    std::panic::catch_unwind(|| {
        let doc = lopdf::Document::load(path).ok()?;
        doc.extract_text(&[1, 2]).ok()
    })
    .ok()
    .flatten()
    .map(|t| squash(&t))
    .filter(|t| !t.is_empty())
}
