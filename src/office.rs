use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::formats::Stats;
use crate::model::{Config, MaskStyle, Rule};
use crate::rules::{CompiledRule, compile_rules, field_columns, match_header};

const CORE_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"/>"#;

const APP_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"/>"#;

const CUSTOM_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"/>"#;

struct Entry {
    name: String,
    data: Vec<u8>,
    is_dir: bool,
    mode: Option<u32>,
}

struct Package {
    entries: Vec<Entry>,
}

impl Package {
    fn index_of(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.name.eq_ignore_ascii_case(name))
    }

    fn text_at(&self, index: usize) -> Option<String> {
        let entry = self.entries.get(index)?;
        if entry.is_dir {
            return None;
        }
        Some(String::from_utf8_lossy(&entry.data).into_owned())
    }

    fn text(&self, name: &str) -> Option<String> {
        self.index_of(name).and_then(|index| self.text_at(index))
    }
}

fn read_package(path: &Path) -> Result<Package, String> {
    read_package_filtered(path, |_| true)
}

/// 按条目名过滤读取 ZIP；未命中的条目不会解压，供预览只读取必要的 XML。
fn read_package_filtered<F>(path: &Path, filter: F) -> Result<Package, String>
where
    F: Fn(&str) -> bool,
{
    let file = File::open(path).map_err(|error| format!("打开文件失败：{error}"))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| "无法读取 Office 文件，请确认文件未加密且格式正确。".to_string())?;
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|error| format!("读取 Office 压缩包失败：{error}"))?;
        let name = file.name().to_string();
        if !filter(&name) {
            continue;
        }
        let is_dir = file.is_dir();
        let mode = file.unix_mode();
        let mut data = Vec::new();
        if !is_dir {
            file.read_to_end(&mut data)
                .map_err(|error| format!("读取 Office 内容失败：{error}"))?;
        }
        entries.push(Entry {
            name,
            data,
            is_dir,
            mode,
        });
    }
    Ok(Package { entries })
}

fn write_package(path: &Path, package: &Package) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建输出目录失败：{error}"))?;
    }
    let file = File::create(path).map_err(|error| format!("创建输出文件失败：{error}"))?;
    let mut writer = ZipWriter::new(file);
    for entry in &package.entries {
        let options = SimpleFileOptions::default()
            .compression_method(if entry.is_dir {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            })
            .unix_permissions(entry.mode.unwrap_or(0o644));
        if entry.is_dir {
            writer
                .add_directory(entry.name.trim_end_matches('/'), options)
                .map_err(|error| format!("写入 Office 目录失败：{error}"))?;
        } else {
            writer
                .start_file(&entry.name, options)
                .map_err(|error| format!("写入 Office 条目失败：{error}"))?;
            writer
                .write_all(&entry.data)
                .map_err(|error| format!("写入 Office 内容失败：{error}"))?;
        }
    }
    writer
        .finish()
        .map_err(|error| format!("完成 Office 文件写入失败：{error}"))?;
    Ok(())
}

fn scrub_metadata(package: &mut Package) {
    for entry in &mut package.entries {
        match entry.name.as_str() {
            "docProps/core.xml" => entry.data = CORE_XML.as_bytes().to_vec(),
            "docProps/app.xml" => entry.data = APP_XML.as_bytes().to_vec(),
            "docProps/custom.xml" => entry.data = CUSTOM_XML.as_bytes().to_vec(),
            _ => {}
        }
    }
    package
        .entries
        .retain(|entry| !entry.name.starts_with("docProps/thumbnail."));
}

use crate::plan::Plan;
pub fn verify(path: &Path, matcher: &aho_corasick::AhoCorasick) -> Result<(), String> {
    let pkg = read_package(path)?;
    for e in pkg
        .entries
        .iter()
        .filter(|e| e.name.ends_with(".xml") || e.name.ends_with(".rels"))
    {
        let xml = std::str::from_utf8(&e.data).map_err(|_| "Office XML 编码异常")?;
        let doc =
            roxmltree::Document::parse(xml).map_err(|_| format!("结构检查失败：{}", e.name))?;
        for node in doc.descendants().filter(|n| n.is_element()) {
            if node.attributes().any(|a| matcher.is_match(a.value()))
                || node.text().is_some_and(|s| matcher.is_match(s))
            {
                return Err(format!("{} 仍含已命中原值，请复核", e.name));
            }
            if node.has_tag_name("p") {
                let joined: String = node
                    .descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect();
                if matcher.is_match(&joined) {
                    return Err("段落复检发现原值残留".into());
                }
            }
        }
    }
    Ok(())
}
pub fn redact_office(
    input: &Path,
    output: Option<&Path>,
    plan: &mut Plan,
    ext: &str,
    config: &Config,
) -> Result<usize, String> {
    let mut package = read_package(input)?;
    for (key, title) in [
        ("/media/", "媒体"),
        ("/embeddings/", "嵌入对象"),
        ("comments", "批注"),
        ("/charts/", "图表"),
    ] {
        let count = package
            .entries
            .iter()
            .filter(|e| !e.is_dir && e.name.to_lowercase().contains(key))
            .count();
        if count > 0 {
            plan.warnings.push(format!("{title} {count} 项待检查"))
        }
    }
    if package
        .entries
        .iter()
        .any(|e| e.name.starts_with("word/") && e.data.windows(6).any(|w| w == b"<w:del"))
    {
        plan.warnings.push("存在修订，需人工检查".into())
    }

    let compiled = compile_rules(&config.rules);
    let mut stats = Stats::default();
    match ext {
        "docx" => {
            let targets = docx_targets(&package);
            if targets.is_empty() {
                return Err("这个 DOCX 文件缺少可处理的正文内容。".to_string());
            }
            for index in targets {
                let xml = package
                    .text_at(index)
                    .ok_or_else(|| "读取 DOCX 内容失败。".to_string())?;
                let redacted = redact_xml_paragraphs(
                    &xml,
                    "w:p",
                    "w:t",
                    &compiled,
                    config.style,
                    &mut stats,
                    plan,
                );
                if redacted != xml {
                    package.entries[index].data = redacted.into_bytes();
                }
            }
        }
        "pptx" => {
            let targets = pptx_targets(&package);
            if targets.is_empty() {
                return Err("这个 PPTX 文件里没有找到幻灯片。".to_string());
            }
            for index in targets {
                let xml = package
                    .text_at(index)
                    .ok_or_else(|| "读取 PPTX 内容失败。".to_string())?;
                let redacted = redact_xml_paragraphs(
                    &xml,
                    "a:p",
                    "a:t",
                    &compiled,
                    config.style,
                    &mut stats,
                    plan,
                );
                if redacted != xml {
                    package.entries[index].data = redacted.into_bytes();
                }
            }
        }
        "xlsx" => {
            let shared = shared_strings(&package);
            stats = redact_xlsx_package(
                &mut package,
                &shared,
                &compiled,
                &config.rules,
                config.style,
                plan,
            )?;
        }
        _ => return Err("暂不支持这种 Office 格式。".to_string()),
    }
    if config.strip_metadata {
        scrub_metadata(&mut package);
    }
    if let Some(output) = output {
        write_package(output, &package)?;
    }
    Ok(stats.hits)
}

fn docx_targets(package: &Package) -> Vec<usize> {
    package
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            !entry.is_dir
                && entry.name.starts_with("word/")
                && !entry.name.contains("/_rels/")
                && (entry.name == "word/document.xml"
                    || (entry.name.starts_with("word/header") && entry.name.ends_with(".xml"))
                    || (entry.name.starts_with("word/footer") && entry.name.ends_with(".xml"))
                    || entry.name == "word/footnotes.xml"
                    || entry.name == "word/endnotes.xml")
        })
        .map(|(index, _)| index)
        .collect()
}

fn pptx_targets(package: &Package) -> Vec<usize> {
    let mut targets: Vec<usize> = package
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            !entry.is_dir
                && !entry.name.contains("/_rels/")
                && entry.name.ends_with(".xml")
                && (entry.name.starts_with("ppt/slides/slide")
                    || entry.name.starts_with("ppt/notesSlides/notesSlide"))
        })
        .map(|(index, _)| index)
        .collect();
    targets.sort_by_key(|index| trailing_number(&package.entries[*index].name));
    targets
}

fn sheet_indices(package: &Package) -> Vec<usize> {
    let mut indices: Vec<usize> = package
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            !entry.is_dir
                && !entry.name.contains("/_rels/")
                && entry.name.starts_with("xl/worksheets/")
                && entry.name.ends_with(".xml")
        })
        .map(|(index, _)| index)
        .collect();
    indices.sort_by_key(|index| trailing_number(&package.entries[*index].name));
    indices
}

fn trailing_number(name: &str) -> usize {
    name.trim_end_matches(".xml")
        .rsplit(|ch: char| !ch.is_ascii_digit())
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn redact_xml_paragraphs(
    xml: &str,
    paragraph_tag: &str,
    text_tag: &str,
    compiled: &[CompiledRule],
    style: MaskStyle,
    stats: &mut Stats,
    plan: &mut Plan,
) -> String {
    let paragraphs = collect_paragraphs(xml, paragraph_tag, text_tag);
    let mut edits: Vec<XmlEdit> = Vec::new();
    for paragraph in &paragraphs {
        if paragraph.runs.is_empty() {
            continue;
        }
        let texts: Vec<String> = paragraph.runs.iter().map(|run| run.text.clone()).collect();
        let (redacted, hits) = crate::rules::apply_runs(&texts, compiled, style, plan);
        stats.record_hits(&hits);
        for (run, new_text) in paragraph.runs.iter().zip(redacted.iter()) {
            if &run.text != new_text {
                edits.push(XmlEdit {
                    start: run.start,
                    end: run.end,
                    replacement: xml_escape(new_text),
                });
            }
        }
    }
    let mut output = xml.to_string();
    apply_edits(&mut output, edits);
    output
}

struct Paragraph {
    text: String,
    runs: Vec<TextRun>,
}

struct TextRun {
    start: usize,
    end: usize,
    text: String,
}

fn collect_paragraphs(xml: &str, paragraph_tag: &str, text_tag: &str) -> Vec<Paragraph> {
    collect_paragraphs_limited(xml, paragraph_tag, text_tag, usize::MAX)
}

fn collect_paragraphs_limited(
    xml: &str,
    paragraph_tag: &str,
    text_tag: &str,
    limit: usize,
) -> Vec<Paragraph> {
    let mut paragraphs = Vec::new();
    let mut position = 0usize;
    while let Some(open) = find_open_tag(xml, paragraph_tag, position) {
        if paragraphs.len() >= limit {
            break;
        }
        let Some(close) = find_close_tag(xml, paragraph_tag, open) else {
            break;
        };
        let mut runs = Vec::new();
        let mut cursor = open;
        while let Some(run_open) = find_open_tag(xml, text_tag, cursor) {
            if run_open >= close {
                break;
            }
            let Some((content_start, content_end, self_closing)) =
                element_content(xml, run_open, text_tag)
            else {
                break;
            };
            if !self_closing && content_end > content_start {
                let raw = &xml[content_start..content_end];
                runs.push(TextRun {
                    start: content_start,
                    end: content_end,
                    text: xml_unescape(raw),
                });
            }
            cursor = content_end.max(run_open + 1);
        }
        let text = runs.iter().map(|run| run.text.as_str()).collect();
        paragraphs.push(Paragraph { text, runs });
        position = close + close_tag_len(paragraph_tag);
    }
    paragraphs
}

fn close_tag_len(tag: &str) -> usize {
    tag.len() + 3
}

fn find_open_tag(xml: &str, tag: &str, from: usize) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut position = from.min(xml.len());
    while let Some(relative) = xml[position..].find(&needle) {
        let at = position + relative;
        let after = at + needle.len();
        match xml[after..].chars().next() {
            Some('>') | Some('/') | Some(' ') | Some('\t') | Some('\n') | Some('\r') => {
                return Some(at);
            }
            _ => {
                position = after;
            }
        }
    }
    None
}

fn find_close_tag(xml: &str, tag: &str, from: usize) -> Option<usize> {
    let needle = format!("</{tag}>");
    xml[from.min(xml.len())..]
        .find(&needle)
        .map(|relative| from + relative)
}

fn element_content(xml: &str, open: usize, tag: &str) -> Option<(usize, usize, bool)> {
    let open_end = open + xml[open..].find('>')?;
    let self_closing = xml[..open_end].ends_with('/');
    if self_closing {
        return Some((open_end + 1, open_end + 1, true));
    }
    let content_start = open_end + 1;
    let close = find_close_tag(xml, tag, content_start)?;
    Some((content_start, close, false))
}

#[derive(Clone)]
struct XmlEdit {
    start: usize,
    end: usize,
    replacement: String,
}

fn apply_edits(xml: &mut String, mut edits: Vec<XmlEdit>) {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.start));
    let mut boundary = xml.len();
    for edit in edits {
        if edit.start < boundary && edit.end <= boundary && edit.start <= edit.end {
            xml.replace_range(edit.start..edit.end, &edit.replacement);
            boundary = edit.start;
        }
    }
}

fn xml_unescape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        rest = &rest[index..];
        let Some(end) = rest.find(';') else {
            output.push_str(rest);
            return output;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| {
                    entity
                        .strip_prefix('#')
                        .and_then(|value| value.parse::<u32>().ok())
                })
                .and_then(char::from_u32),
        };
        if let Some(ch) = decoded {
            output.push(ch);
        } else {
            output.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    output
}

fn xml_escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            _ => output.push(ch),
        }
    }
    output
}

#[derive(Clone)]
enum CellKind {
    Shared(usize),
    Inline,
    Value,
}

#[derive(Clone)]
struct SheetCell {
    col: usize,
    reference: String,
    style: Option<String>,
    text: String,
    kind: CellKind,
    start: usize,
    end: usize,
}

fn shared_strings(package: &Package) -> Vec<String> {
    let Some(xml) = package.text("xl/sharedStrings.xml") else {
        return Vec::new();
    };
    parse_shared_strings(&xml)
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut position = 0usize;
    while let Some(open) = find_open_tag(xml, "si", position) {
        let Some(close) = find_close_tag(xml, "si", open) else {
            break;
        };
        values.push(collect_t_text(&xml[open..close]));
        position = close + close_tag_len("si");
    }
    values
}

fn collect_t_text(fragment: &str) -> String {
    let mut text = String::new();
    let mut position = 0usize;
    while let Some(open) = find_open_tag(fragment, "t", position) {
        let Some((start, end, self_closing)) = element_content(fragment, open, "t") else {
            break;
        };
        if !self_closing && end > start {
            text.push_str(&xml_unescape(&fragment[start..end]));
        }
        position = end.max(open + 1);
    }
    text
}

fn parse_sheet_xml(xml: &str, shared: &[String]) -> Vec<Vec<SheetCell>> {
    parse_sheet_xml_limited(xml, shared, usize::MAX)
}

fn parse_sheet_xml_limited(xml: &str, shared: &[String], limit: usize) -> Vec<Vec<SheetCell>> {
    let mut rows = Vec::new();
    let mut position = 0usize;
    while let Some(row_open) = find_open_tag(xml, "row", position) {
        if rows.len() >= limit {
            break;
        }
        let Some(row_close) = find_close_tag(xml, "row", row_open) else {
            break;
        };
        let mut cells = Vec::new();
        let mut cursor = row_open;
        while let Some(cell_open) = find_open_tag(xml, "c", cursor) {
            if cell_open >= row_close {
                break;
            }
            let Some(cell) = parse_cell(xml, cell_open, shared) else {
                break;
            };
            cursor = cell.end;
            cells.push(cell);
        }
        if !cells.is_empty() {
            cells.sort_by_key(|cell| cell.col);
            rows.push(cells);
        }
        position = row_close + close_tag_len("row");
    }
    rows
}

fn parse_cell(xml: &str, open: usize, shared: &[String]) -> Option<SheetCell> {
    let open_end = open + xml[open..].find('>')?;
    let open_tag = &xml[open..=open_end];
    let self_closing = open_tag.ends_with("/>");
    let reference = attribute(open_tag, "r").unwrap_or_default();
    let col = column_index(&reference).unwrap_or(0);
    let style = attribute(open_tag, "s");
    let kind_name = attribute(open_tag, "t");
    let (end, content) = if self_closing {
        (open_end + 1, "")
    } else {
        let close = find_close_tag(xml, "c", open_end + 1)?;
        (close + close_tag_len("c"), &xml[open_end + 1..close])
    };
    let (text, kind) = match kind_name.as_deref() {
        Some("s") => {
            let value = element_text(content, "v").unwrap_or_default();
            let index = value.trim().parse::<usize>().unwrap_or(usize::MAX);
            (
                shared.get(index).cloned().unwrap_or_default(),
                CellKind::Shared(index),
            )
        }
        Some("inlineStr") => (collect_t_text(content), CellKind::Inline),
        _ => (
            xml_unescape(&element_text(content, "v").unwrap_or_default()),
            CellKind::Value,
        ),
    };
    Some(SheetCell {
        col,
        reference,
        style,
        text,
        kind,
        start: open,
        end,
    })
}

fn element_text(fragment: &str, tag: &str) -> Option<String> {
    let open = find_open_tag(fragment, tag, 0)?;
    let (start, end, self_closing) = element_content(fragment, open, tag)?;
    if self_closing {
        return Some(String::new());
    }
    Some(xml_unescape(&fragment[start..end]))
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    for (index, _) in tag.match_indices(name) {
        let before = tag[..index].chars().next_back();
        let is_boundary = matches!(
            before,
            Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('<')
        );
        if !is_boundary {
            continue;
        }
        let rest = &tag[index + name.len()..];
        if !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value = &rest[1..];
        let end = value.find(quote)?;
        return Some(value[..end].to_string());
    }
    None
}

fn column_index(reference: &str) -> Option<usize> {
    let letters: String = reference
        .chars()
        .take_while(|ch| ch.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() {
        return None;
    }
    let mut value = 0usize;
    for ch in letters.chars() {
        value = value * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    Some(value.saturating_sub(1))
}

fn header_mapping(
    rows: &[Vec<SheetCell>],
    rules: &[Rule],
) -> (Option<usize>, Vec<Option<(String, String)>>) {
    for (index, row) in rows.iter().enumerate().take(8) {
        if row.is_empty() {
            continue;
        }
        let width = row.iter().map(|cell| cell.col + 1).max().unwrap_or(0);
        let mut headers = vec![String::new(); width];
        for cell in row {
            headers[cell.col] = cell.text.clone();
        }
        if headers
            .iter()
            .any(|header| match_header(header, rules).is_some())
        {
            return (Some(index), field_columns(&headers, rules));
        }
    }
    (None, Vec::new())
}

fn build_inline_cell(cell: &SheetCell, text: &str) -> String {
    let mut output = String::from("<c");
    if !cell.reference.is_empty() {
        output.push_str(&format!(" r=\"{}\"", cell.reference));
    }
    if let Some(style) = &cell.style {
        output.push_str(&format!(" s=\"{style}\""));
    }
    output.push_str(" t=\"inlineStr\"><is><t xml:space=\"preserve\">");
    output.push_str(&xml_escape(text));
    output.push_str("</t></is></c>");
    output
}

fn build_shared_xml(values: &[String]) -> Vec<u8> {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
    );
    xml.push_str(&format!(
        "count=\"{}\" uniqueCount=\"{}\">",
        values.len(),
        values.len()
    ));
    for value in values {
        xml.push_str("<si><t xml:space=\"preserve\">");
        xml.push_str(&xml_escape(value));
        xml.push_str("</t></si>");
    }
    xml.push_str("</sst>");
    xml.into_bytes()
}

fn redact_xlsx_package(
    package: &mut Package,
    shared: &[String],
    compiled: &[CompiledRule],
    rules: &[Rule],
    style: MaskStyle,
    plan: &mut Plan,
) -> Result<Stats, String> {
    let sheets = sheet_indices(package);
    if sheets.is_empty() {
        return Err("这个 XLSX 文件里没有找到工作表。".to_string());
    }
    let mut shared_out = shared.to_vec();
    let mut touched = std::collections::HashSet::new();
    let mut retained = std::collections::HashSet::new();
    let mut stats = Stats::default();

    for index in sheets {
        let xml = package
            .text_at(index)
            .ok_or_else(|| "读取工作表内容失败。".to_string())?;
        let rows = parse_sheet_xml(&xml, shared);
        if rows.is_empty() {
            continue;
        }
        let (header_index, mapping) = header_mapping(&rows, rules);
        let mut edits = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            for cell in row {
                let field = mapping.get(cell.col).and_then(Option::as_ref).filter(|_| {
                    header_index.is_some_and(|h| i > h) && !cell.text.trim().is_empty()
                });
                let result = if let Some((_, label)) = field {
                    stats.record(label);
                    plan.mask(style, label, &cell.text)
                } else {
                    let r = crate::rules::apply(&cell.text, compiled, style, plan);
                    stats.record_hits(&r.hits);
                    r.text
                };
                plan.block(&cell.text, &result);
                if let CellKind::Shared(idx) = &cell.kind {
                    if result == cell.text {
                        retained.insert(*idx);
                    } else {
                        touched.insert(*idx);
                    }
                }
                if result != cell.text {
                    edits.push(XmlEdit {
                        start: cell.start,
                        end: cell.end,
                        replacement: build_inline_cell(cell, &result),
                    });
                }
            }
        }
        if !edits.is_empty() {
            let mut output = xml.clone();
            apply_edits(&mut output, edits);
            package.entries[index].data = output.into_bytes();
        }
    }

    for &idx in touched.difference(&retained) {
        if let Some(v) = shared_out.get_mut(idx) {
            v.clear()
        }
    }
    if !touched.is_disjoint(&retained) {
        plan.warnings.push("非敏感列保留了同值文本，请核对".into())
    }
    if let Some(shared_index) = package.index_of("xl/sharedStrings.xml") {
        package.entries[shared_index].data = build_shared_xml(&shared_out);
    }

    Ok(stats)
}
#[cfg(test)]
mod workbook_tests {
    use super::*;
    #[test]
    fn title_and_shared_values_are_handled_per_cell() {
        let sheet = r#"<worksheet><sheetData><row><c r="A1" t="inlineStr"><is><t>电话：13800138000</t></is></c></row><row><c r="A2" t="inlineStr"><is><t>姓名</t></is></c></row><row><c r="A3" t="s"><v>0</v></c><c r="B3" t="s"><v>0</v></c></row></sheetData></worksheet>"#;
        let mut pkg = Package {
            entries: vec![Entry {
                name: "xl/worksheets/sheet1.xml".into(),
                data: sheet.as_bytes().to_vec(),
                is_dir: false,
                mode: None,
            }],
        };
        let rules = crate::model::default_rules();
        let mut plan = Plan::default();
        let shared = vec!["长安".to_string()];
        redact_xlsx_package(
            &mut pkg,
            &shared,
            &compile_rules(&rules),
            &rules,
            MaskStyle::Tag,
            &mut plan,
        )
        .unwrap();
        let rows = parse_sheet_xml(&pkg.text_at(0).unwrap(), &shared);
        assert_eq!(rows[0][0].text, "电话：[电话]");
        assert_eq!(rows[2][0].text, "[姓名]");
        assert_eq!(rows[2][1].text, "长安");
        assert_eq!(plan.findings.len(), 2);
    }
}
#[cfg(test)]
mod roundtrip_tests {
    use super::*;
    #[test]
    fn docx_export_reopens_and_checks_hidden_parts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.docx");
        let out = dir.path().join("out");
        let entry = |name: &str, xml: &str| Entry {
            name: name.into(),
            data: xml.as_bytes().to_vec(),
            is_dir: false,
            mode: None,
        };
        let mut pkg = Package {
            entries: vec![entry(
                "word/document.xml",
                r#"<w:document xmlns:w="urn:word"><w:p><w:r><w:t>电话：138</w:t></w:r><w:r><w:t>00138000</w:t></w:r></w:p></w:document>"#,
            )],
        };
        write_package(&path, &pkg).unwrap();
        let config = Config::default();
        let export = || crate::formats::redact_file(&path, &out, &config, Default::default());
        let result = export().unwrap();
        let doc = read_package(&result.output).unwrap().text_at(0).unwrap();
        assert!(doc.contains("[电话]"));
        assert!(!doc.contains("00138000"));
        pkg.entries.push(entry(
            "word/comments.xml",
            "<comments><t>13800138000</t></comments>",
        ));
        write_package(&path, &pkg).unwrap();
        assert!(export().unwrap_err().contains("原值"));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    }
}
