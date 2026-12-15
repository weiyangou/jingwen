use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const APP_NAME: &str = "净文";
pub const APP_SUBTITLE: &str = "REDACT STUDIO";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskStyle {
    Star,
    #[default]
    Tag,
    Number,
    Remove,
}

impl MaskStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Star => "星号遮盖",
            Self::Number => "编号标签",
            Self::Tag => "标签替换",
            Self::Remove => "直接删除",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Star => "敏感内容替换为圆点",
            Self::Number => "同值使用相同编号",
            Self::Tag => "保留字段语义，如 [手机号]",
            Self::Remove => "仅移除敏感内容，不留占位",
        }
    }

    pub fn replacement(self, label: &str) -> String {
        match self {
            Self::Star => "••••••".to_string(),
            Self::Tag | Self::Number => format!("[{}]", label.trim()),
            Self::Remove => String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleSpec {
    Regex { pattern: String },
    Keyword { text: String },
    Field { fields: Vec<String> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub token: String,
    pub spec: RuleSpec,
    pub enabled: bool,
    #[serde(default)]
    pub builtin: bool,
}

impl Rule {
    pub fn custom(id: String, name: String, detail: String, token: String, spec: RuleSpec) -> Self {
        Self {
            id,
            name,
            detail,
            token,
            spec,
            enabled: true,
            builtin: false,
        }
    }
}

fn regex_rule(
    id: &str,
    name: &str,
    detail: &str,
    token: &str,
    pattern: &str,
    enabled: bool,
) -> Rule {
    Rule {
        id: id.to_string(),
        name: name.to_string(),
        detail: detail.to_string(),
        token: token.to_string(),
        spec: RuleSpec::Regex {
            pattern: pattern.to_string(),
        },
        enabled,
        builtin: true,
    }
}

fn field_rule(
    id: &str,
    name: &str,
    detail: &str,
    token: &str,
    fields: &[&str],
    enabled: bool,
) -> Rule {
    Rule {
        id: id.to_string(),
        name: name.to_string(),
        detail: detail.to_string(),
        token: token.to_string(),
        spec: RuleSpec::Field {
            fields: fields.iter().map(|s| s.to_string()).collect(),
        },
        enabled,
        builtin: true,
    }
}

pub fn default_rules() -> Vec<Rule> {
    vec![
        regex_rule(
            "id-card",
            "身份证号",
            "18 位居民身份证号码",
            "身份证",
            r"[1-9]\d{5}(?:18|19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx]",
            true,
        ),
        regex_rule(
            "phone",
            "电话号码",
            "手机号与带区号的固定电话",
            "电话",
            r"(?:\+?86[ -]?)?1[3-9]\d[ -]?\d{4}[ -]?\d{4}|(?:\(?0\d{2,3}\)?[ -]?)\d{7,8}",
            true,
        ),
        regex_rule(
            "bank-card",
            "银行卡号",
            "13–19 位银行卡与信用卡号",
            "银行卡",
            r"(?:62|4\d|5[1-5])(?:[ -]?\d){11,17}",
            true,
        ),
        regex_rule(
            "email",
            "电子邮箱",
            "常见的邮箱地址格式",
            "邮箱",
            r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
            true,
        ),
        regex_rule(
            "ipv4",
            "IPv4 地址",
            "网络与日志中的 IPv4 地址",
            "IP",
            r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b",
            true,
        ),
        regex_rule(
            "api-key",
            "API 密钥",
            "sk-、AKIA、GitHub Token、JWT 等",
            "密钥",
            r"\b(?:sk-[A-Za-z0-9_\-]{12,}|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9\-]{10,}|eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{8,})\b",
            true,
        ),
        field_rule(
            "person-name",
            "姓名字段",
            "姓名：张三、联系人=李四",
            "姓名",
            &[
                "姓名",
                "名字",
                "联系人",
                "客户姓名",
                "收件人",
                "收货人",
                "真实姓名",
                "员工姓名",
            ],
            true,
        ),
        field_rule(
            "address",
            "地址字段",
            "住址、收货地址、通讯地址",
            "地址",
            &[
                "地址",
                "住址",
                "家庭住址",
                "收货地址",
                "通讯地址",
                "联系地址",
                "办公地址",
            ],
            true,
        ),
        field_rule(
            "company",
            "单位字段",
            "公司、工作单位、企业名称",
            "单位",
            &[
                "公司",
                "单位",
                "工作单位",
                "公司名称",
                "企业名称",
                "所属单位",
            ],
            true,
        ),
        field_rule(
            "secret-field",
            "密码与令牌",
            "password=、token:、密钥字段",
            "敏感字段",
            &[
                "密码",
                "口令",
                "密钥",
                "token",
                "api_key",
                "apikey",
                "access_token",
                "refresh_token",
                "secret",
                "client_secret",
                "password",
                "passwd",
            ],
            true,
        ),
    ]
}

pub fn is_supported(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "txt"
            | "md"
            | "markdown"
            | "csv"
            | "tsv"
            | "json"
            | "jsonl"
            | "xml"
            | "html"
            | "htm"
            | "yaml"
            | "yml"
            | "ini"
            | "conf"
            | "log"
            | "docx"
            | "xlsx"
            | "pptx"
    )
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn format_label(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "txt" => "TXT",
        "md" | "markdown" => "MD",
        "csv" => "CSV",
        "tsv" => "TSV",
        "json" => "JSON",
        "jsonl" => "JSONL",
        "xml" => "XML",
        "html" | "htm" => "HTML",
        "yaml" | "yml" => "YAML",
        "ini" | "conf" => "INI",
        "log" => "LOG",
        "docx" => "DOCX",
        "xlsx" => "XLSX",
        "pptx" => "PPTX",
        _ => "FILE",
    }
}

pub fn format_tone(path: &Path) -> FormatTone {
    match extension(path).as_str() {
        "docx" => FormatTone::Blue,
        "xlsx" | "csv" | "tsv" => FormatTone::Green,
        "pptx" => FormatTone::Orange,
        "json" | "xml" | "html" | "htm" => FormatTone::Purple,
        _ => FormatTone::Neutral,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatTone {
    Blue,
    Green,
    Orange,
    Purple,
    Neutral,
}

#[derive(Clone, Debug, Default)]
pub struct HitCount {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Preview {
    pub original: String,
    pub redacted: String,
    pub hits: usize,
    pub stats: Vec<HitCount>,
    pub truncated: bool,
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub enum FileStatus {
    Pending,
    Processing,
    Done { output: PathBuf, hits: usize },
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    pub status: FileStatus,
    /// 规则或替换方式在上次处理之后发生变化，已有输出可能过期。
    pub stale: bool,
}

impl FileEntry {
    pub fn new(path: PathBuf) -> Self {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self {
            path,
            size,
            status: FileStatus::Pending,
            stale: false,
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未命名文件")
            .to_string()
    }

    pub fn reset(&mut self) {
        self.status = FileStatus::Pending;
        self.stale = false;
    }
}

pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub style: MaskStyle,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default = "default_true")]
    pub strip_metadata: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            style: MaskStyle::Tag,
            rules: default_rules(),
            strip_metadata: true,
        }
    }
}

impl Config {
    pub fn merged(mut self) -> Self {
        let saved = std::mem::take(&mut self.rules);
        let mut merged = default_rules();
        for rule in &mut merged {
            if let Some(saved_rule) = saved_rule(&saved, &rule.id) {
                rule.enabled = saved_rule.enabled;
            }
        }
        for rule in saved.into_iter().filter(|rule| !rule.builtin) {
            if !merged.iter().any(|existing| existing.id == rule.id) {
                merged.push(rule);
            }
        }
        self.rules = merged;
        self
    }

    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str::<Config>(&raw)
            .map(Self::merged)
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, raw);
        }
    }
}

fn saved_rule<'a>(rules: &'a [Rule], id: &str) -> Option<&'a Rule> {
    rules.iter().find(|rule| rule.id == id)
}

fn config_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("APPDATA") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("Jingwen").join("config.json"));
        }
    }
    std::env::current_dir()
        .ok()
        .map(|dir| dir.join("jingwen.config.json"))
}

pub fn new_custom_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("custom-{millis}")
}
