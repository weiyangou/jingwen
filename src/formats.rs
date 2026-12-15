use std::fs;

use std::path::{Path, PathBuf};

use csv::{ReaderBuilder, WriterBuilder};

use crate::model::{Config, HitCount, MaskStyle};
use crate::rules::{CompiledRule, Hit, apply, compile_rules, field_columns};

use crate::plan::{Choices, Plan};
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub hits: usize,
    pub counts: Vec<HitCount>,
}

impl Stats {
    pub fn record(&mut self, label: &str) {
        self.hits += 1;
        if let Some(entry) = self.counts.iter_mut().find(|entry| entry.label == label) {
            entry.count += 1;
        } else {
            self.counts.push(HitCount {
                label: label.to_string(),
                count: 1,
            });
        }
    }

    pub fn record_hits(&mut self, hits: &[Hit]) {
        for hit in hits {
            self.record(&hit.label);
        }
    }
}

#[derive(Debug)]
pub struct Processed {
    pub report: String,
    pub output: PathBuf,
    pub hits: usize,
}

pub fn is_office_ext(ext: &str) -> bool {
    matches!(ext, "docx" | "xlsx" | "pptx")
}

pub fn read_text_file(path: &Path) -> Result<(String, Option<String>), String> {
    let bytes = fs::read(path).map_err(|error| format!("读取文件失败：{error}"))?;
    Ok(decode_text(&bytes, true))
}

fn decode_text(bytes: &[u8], complete: bool) -> (String, Option<String>) {
    if bytes.is_empty() {
        return (String::new(), None);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8_lossy(&bytes[3..]).into_owned();
        return (text, Some("已识别 UTF-8 BOM".to_string()));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = utf16_payload(&bytes[2..], complete);
        let (text, _, _) = encoding_rs::UTF_16LE.decode(payload);
        return (text.into_owned(), Some("已按 UTF-16 LE 解码".to_string()));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let payload = utf16_payload(&bytes[2..], complete);
        let (text, _, _) = encoding_rs::UTF_16BE.decode(payload);
        return (text.into_owned(), Some("已按 UTF-16 BE 解码".to_string()));
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_string(), None),
        Err(error) => {
            // 前缀读取可能截断在 UTF-8 字符中间：只有非法字节位于末尾时才按 UTF-8
            // 边界回退；其余情况沿用原有 GB18030 兼容解码。
            let tail_cut = !complete
                && (error.error_len().is_none()
                    || error.valid_up_to() + error.error_len().unwrap_or(0) == bytes.len());
            if tail_cut {
                let valid = &bytes[..error.valid_up_to()];
                (String::from_utf8_lossy(valid).into_owned(), None)
            } else {
                let (text, _, _) = encoding_rs::GB18030.decode(bytes);
                (
                    text.into_owned(),
                    Some("已按 GB18030 兼容编码解码".to_string()),
                )
            }
        }
    }
}

fn utf16_payload(bytes: &[u8], complete: bool) -> &[u8] {
    if !complete && bytes.len() % 2 == 1 {
        &bytes[..bytes.len() - 1]
    } else {
        bytes
    }
}

struct Table {
    rows: Vec<Vec<String>>,
}

fn read_table(content: &str, delimiter: u8) -> Result<Table, String> {
    let mut reader = ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .has_headers(false)
        .from_reader(content.as_bytes());
    let mut rows = Vec::new();

    for record in reader.records() {
        let record = record.map_err(|error| format!("表格解析失败：{error}"))?;
        let mut row: Vec<String> = record.iter().map(|cell| cell.to_string()).collect();
        if let Some(first) = row.first_mut() {
            if let Some(stripped) = first.strip_prefix('\u{feff}') {
                *first = stripped.to_string();
            }
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("文件为空，或无法识别出表格内容。".to_string());
    }
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(width, String::new());
    }
    Ok(Table { rows })
}

#[cfg(test)]
pub(crate) fn redact_table_rows(
    rows: &[Vec<String>],
    mapping: &[Option<(String, String)>],
    rules: &[crate::model::Rule],
    style: MaskStyle,
) -> (Vec<Vec<String>>, Stats) {
    let compiled = compile_rules(rules);
    redact_table_rows_compiled(rows, mapping, &compiled, style, &mut Plan::default())
}

pub(crate) fn redact_table_rows_compiled(
    rows: &[Vec<String>],
    mapping: &[Option<(String, String)>],
    compiled: &[CompiledRule],
    style: MaskStyle,
    plan: &mut Plan,
) -> (Vec<Vec<String>>, Stats) {
    let mut stats = Stats::default();
    let mut output = Vec::with_capacity(rows.len());
    for (row_index, row) in rows.iter().enumerate() {
        let mut new_row = Vec::with_capacity(row.len());
        for (column, cell) in row.iter().enumerate() {
            let is_header = row_index == 0;
            let field = mapping.get(column).and_then(|item| item.as_ref());
            if !is_header && !cell.trim().is_empty() {
                if let Some((_, label)) = field {
                    new_row.push(plan.mask(style, label, cell));
                    stats.record(label);
                    continue;
                }
            }
            let redaction = apply(cell, compiled, style, plan);
            stats.record_hits(&redaction.hits);
            new_row.push(redaction.text);
        }
        plan.block(&row.join("\t"), &new_row.join("\t"));
        output.push(new_row);
    }
    (output, stats)
}

fn redact_table_file(
    input: &Path,
    output: Option<&Path>,
    plan: &mut Plan,
    ext: &str,
    config: &Config,
) -> Result<usize, String> {
    let (content, _) = read_text_file(input)?;
    let delimiter = if ext == "tsv" { b'\t' } else { b',' };
    let table = read_table(&content, delimiter)?;
    let mapping = table
        .rows
        .first()
        .map(|headers| field_columns(headers, &config.rules))
        .unwrap_or_default();
    let compiled = compile_rules(&config.rules);
    let (rows, stats) =
        redact_table_rows_compiled(&table.rows, &mapping, &compiled, config.style, plan);
    let Some(output) = output else {
        return Ok(stats.hits);
    };
    let mut writer = WriterBuilder::new()
        .delimiter(delimiter)
        .from_writer(Vec::new());
    for row in &rows {
        writer
            .write_record(row)
            .map_err(|error| format!("写入表格失败：{error}"))?;
    }
    let bytes = writer
        .into_inner()
        .map_err(|error| format!("写入表格失败：{error}"))?;
    let mut payload = Vec::with_capacity(bytes.len() + 3);
    payload.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    payload.extend_from_slice(&bytes);
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建输出目录失败：{error}"))?;
    }
    fs::write(output, payload).map_err(|error| format!("写入输出文件失败：{error}"))?;
    Ok(stats.hits)
}

pub fn scan(
    input: &Path,
    output: Option<&Path>,
    config: &Config,
    choices: Choices,
) -> Result<Plan, String> {
    let mut plan = Plan::default();
    plan.choices = choices;
    for rule in config.rules.iter().filter(|r| r.enabled) {
        crate::rules::validate_rule(rule)?;
    }
    let ext = extension(input);
    if is_office_ext(&ext) {
        crate::office::redact_office(input, output, &mut plan, &ext, config)?;
    } else if matches!(ext.as_str(), "csv" | "tsv") {
        redact_table_file(input, output, &mut plan, &ext, config)?;
    } else {
        let (content, note) = read_text_file(input)?;
        if let Some(note) = note {
            plan.warnings.push(note)
        }
        let redaction = apply(
            &content,
            &compile_rules(&config.rules),
            config.style,
            &mut plan,
        );
        let mut text = redaction.text;
        if matches!(ext.as_str(), "json" | "jsonl") {
            // 原文中的裸数字替换为合法 JSON 字符串，避免生成无效的标签字面量。
            let mut quoted = false;
            let mut escaped = false;
            let mut cursor = 0;
            text.clear();
            for h in redaction.hits {
                let prefix = &content[cursor..h.start];
                text.push_str(prefix);
                for c in prefix.chars() {
                    if escaped {
                        escaped = false
                    } else if quoted && c == '\\' {
                        escaped = true
                    } else if c == '"' {
                        quoted = !quoted
                    }
                }
                let raw = &content[h.start..h.end];
                if raw == h.replacement {
                    text.push_str(raw)
                } else {
                    let encoded =
                        serde_json::to_string(&h.replacement).map_err(|e| e.to_string())?;
                    if quoted {
                        text.push_str(&encoded[1..encoded.len() - 1])
                    } else {
                        text.push_str(&encoded)
                    }
                }
                cursor = h.end;
            }
            text.push_str(&content[cursor..]);
        }
        if config.strip_metadata && matches!(ext.as_str(), "html" | "htm") {
            text = strip_html_meta(&text)
        }
        plan.block(&content, &text);
        if let Some(output) = output {
            fs::write(output, text).map_err(|e| e.to_string())?;
        }
    }
    Ok(plan)
}
fn verify(path: &Path, ext: &str, plan: &Plan) -> Result<(), String> {
    let ignored: std::collections::HashSet<_> = plan
        .findings
        .iter()
        .filter(|f| f.ignored)
        .map(|f| f.value.as_str())
        .collect();
    let values: std::collections::HashSet<_> = plan
        .findings
        .iter()
        .filter(|f| {
            !f.ignored && f.value.chars().count() >= 6 && !ignored.contains(f.value.as_str())
        })
        .map(|f| f.value.as_str())
        .collect();
    let matcher = aho_corasick::AhoCorasick::new(values).map_err(|_| "无法构建残留检查器")?;
    if is_office_ext(ext) {
        return crate::office::verify(path, &matcher);
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let json = |s: &str| {
        serde_json::from_str::<serde_json::Value>(s)
            .map(|_| ())
            .map_err(|e| format!("JSON 结构检查失败：{e}"))
    };
    match ext {
        "json" => json(&text)?,
        "jsonl" => {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                json(line)?;
            }
        }
        "xml" => {
            roxmltree::Document::parse(&text).map_err(|e| format!("XML 结构检查失败：{e}"))?;
        }
        "csv" | "tsv" => {
            read_table(&text, if ext == "csv" { b',' } else { b'\t' })?;
        }
        _ => {}
    }
    if matcher.is_match(&text) {
        return Err("复检发现原值残留，已停止输出".into());
    }
    Ok(())
}
pub fn redact_file(
    input: &Path,
    dir: &Path,
    config: &Config,
    choices: Choices,
) -> Result<Processed, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = tempfile::NamedTempFile::new_in(dir)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let plan = scan(input, Some(&temp), config, choices)?;
    let ext = extension(input);
    verify(&temp, &ext, &plan)?;
    let hits = plan.findings.iter().filter(|f| !f.ignored).count();
    let stem = input.file_stem().ok_or("文件名无效")?.to_string_lossy();
    let mut temp = temp;
    for n in 1..=10000 {
        let output = if n == 1 {
            dir.join(input.file_name().unwrap())
        } else {
            dir.join(format!("{stem}_{n}.{ext}"))
        };
        match temp.persist_noclobber(&output) {
            Ok(()) => {
                let report = format!(
                    "已输出 · 替换 {hits} 处 · 忽略 {} 处 · 复检通过 {}",
                    plan.findings.len() - hits,
                    plan.warnings.join("；")
                );
                return Ok(Processed {
                    output,
                    hits,
                    report,
                });
            }
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.path,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("输出目录重名文件过多".into())
}

fn strip_html_meta(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.to_lowercase().find("<meta") {
        let lower = rest.to_lowercase();
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let tag = &rest[start..start + end + 1];
        let tag_lower = tag.to_lowercase();
        let sensitive = tag_lower.contains("author")
            || tag_lower.contains("generator")
            || tag_lower.contains("company")
            || tag_lower.contains("last-modified");
        output.push_str(&rest[..start]);
        if !sensitive {
            output.push_str(tag);
        }
        rest = &rest[start + end + 1..];
    }
    output.push_str(rest);
    output
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|value| value.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::default_rules;

    #[test]
    fn table_field_header_masks_whole_cell() {
        let rows = vec![
            vec!["姓名".to_string(), "电话".to_string()],
            vec!["张三".to_string(), "13800138000".to_string()],
        ];
        let mapping = field_columns(&rows[0], &default_rules());
        let (out, stats) = redact_table_rows(&rows, &mapping, &default_rules(), MaskStyle::Tag);
        assert_eq!(out[1][0], "[姓名]");
        assert_eq!(out[1][1], "[电话]");
        assert_eq!(stats.hits, 2);
    }
}
#[cfg(test)]
mod export_tests {
    use super::*;
    #[test]
    fn scan_tail_and_never_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("sample.txt");
        let out = dir.path().join("out");
        fs::write(&input, format!("{}电话：13800138000", "长".repeat(12000))).unwrap();
        let config = Config::default();
        let plan = scan(&input, None, &config, Choices::default()).unwrap();
        assert!(plan.clipped);
        assert_eq!(plan.findings.len(), 1);
        let first = redact_file(&input, &out, &config, Choices::default()).unwrap();
        let second = redact_file(&input, &out, &config, Choices::default()).unwrap();
        assert_ne!(first.output, second.output);
        assert!(
            fs::read_to_string(first.output)
                .unwrap()
                .ends_with("[电话]")
        );
    }
    #[test]
    fn reject_malformed_output() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("bad.json");
        let out = dir.path().join("out");
        fs::write(&input, "{broken").unwrap();
        assert!(redact_file(&input, &out, &Config::default(), Choices::default()).is_err());
        assert_eq!(fs::read_dir(out).unwrap().count(), 0);
    }
}

#[cfg(test)]
mod json_tests {
    use super::*;
    #[test]
    fn numeric_phone_remains_valid_json() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("data.json");
        fs::write(&input, r#"{"phone":13800138000,"姓名":"张三"}"#).unwrap();
        let result = redact_file(
            &input,
            &dir.path().join("out"),
            &Config::default(),
            Choices::default(),
        )
        .unwrap();
        let item: serde_json::Value =
            serde_json::from_slice(&fs::read(result.output).unwrap()).unwrap();
        assert_eq!(item["phone"], "[电话]");
        assert_eq!(item["姓名"], "[姓名]");
    }
}
