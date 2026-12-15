#[path = "chrome.rs"]
mod chrome;
use gpui::WindowControlArea;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AnyElement, BoxShadow, ClipboardItem, Context, Div, Entity, ExternalPaths, FontWeight,
    KeyDownEvent, PathPromptOptions, Render, Window, div, hsla, prelude::*, px, rgb,
};

use crate::formats::{redact_file, scan};
use crate::input::TextInput;
use crate::model::{
    APP_NAME, Config, FileEntry, FileStatus, FormatTone, MaskStyle, Preview, Rule, RuleSpec,
    format_label, format_tone, human_size, is_supported, new_custom_id,
};
use crate::plan::{Choices, Plan};
use crate::rules::validate_rule;
use std::collections::HashMap;

/// 画布
const CANVAS: u32 = 0xF5F5F2;
/// 文档纸 / 面板
const PAPER: u32 = 0xFFFFFF;
/// 主文字
const INK: u32 = 0x17181A;
/// 次级文字
const INK_SOFT: u32 = 0x5F6064;
/// 弱文字
const MUTED: u32 = 0x72736F;
/// 分隔线
const LINE: u32 = 0xE7E6E1;
/// 更浅的分隔线
const LINE_SOFT: u32 = 0xEFEEEB;

/// 侧栏石墨底
const SIDEBAR: u32 = 0x192321;
const SIDEBAR_HOVER: u32 = 0x22302D;
const SIDEBAR_ACTIVE: u32 = 0x30433E;
const SIDEBAR_LINE: u32 = 0x2E3C38;
const SIDEBAR_TEXT: u32 = 0xECECEA;
const SIDEBAR_MUTED: u32 = 0xA0AFAA;

/// 朱红强调色
const ACCENT: u32 = 0xD65035;
const ACCENT_HOVER: u32 = 0xCB442D;
const ACCENT_ACTIVE: u32 = 0xB63B26;
const ACCENT_SOFT: u32 = 0xFBEAE6;
const ACCENT_INK: u32 = 0xB03A26;

const OK: u32 = 0x2E9E6B;
const OK_SOFT: u32 = 0xE7F4ED;

const WARN_SOFT: u32 = 0xFAF1E1;
const ERR: u32 = 0xC0392B;
const ERR_SOFT: u32 = 0xFBEBE9;

/// 预览防抖时间
const PREVIEW_DEBOUNCE_MS: u64 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleKind {
    Field,
    Keyword,
    Regex,
}

impl RuleKind {
    fn label(self) -> &'static str {
        match self {
            Self::Field => "字段",
            Self::Keyword => "关键词",
            Self::Regex => "正则",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Field => "支持逗号分隔多个字段，如：姓名，联系人",
            Self::Keyword => "按原文匹配，忽略英文大小写",
            Self::Regex => "Rust 正则语法，如：\\bEMP-\\d{6}\\b",
        }
    }
}

pub struct JingwenApp {
    files: Vec<FileEntry>,
    selected: Option<usize>,
    rules: Vec<Rule>,
    style: MaskStyle,
    strip_metadata: bool,
    preview: Option<Preview>,
    reports: Vec<String>,
    numbers: crate::plan::Numbers,
    plan: Plan,
    choices: HashMap<PathBuf, Choices>,
    clip: Option<String>,
    clip_choices: Choices,
    cursor: usize,
    review: bool,
    restored: Option<String>,
    preview_show_original: bool,
    preview_loading: bool,
    preview_error: Option<String>,
    preview_seq: u64,
    processing: bool,
    process_total: usize,
    process_done: usize,
    last_output_dir: Option<PathBuf>,
    status: String,
    status_error: bool,
    add_rule_kind: RuleKind,
    add_rule_open: bool,
    rule_name: Entity<TextInput>,
    rule_value: Entity<TextInput>,
    rule_error: Option<String>,
}

impl JingwenApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let config = Config::load();
        let rule_name = cx.new(|cx| TextInput::new("规则名称（可选）", "", cx));
        let rule_value = cx.new(|cx| TextInput::new("字段名 / 关键词 / 正则表达式", "", cx));
        Self {
            files: Vec::new(),
            selected: None,
            rules: config.rules,
            style: config.style,
            strip_metadata: config.strip_metadata,
            preview: None,
            reports: vec![],
            numbers: Default::default(),
            plan: Plan::default(),
            choices: HashMap::new(),
            clip: None,
            clip_choices: Choices::default(),
            cursor: 0,
            review: false,
            restored: None,
            preview_show_original: false,
            preview_loading: false,
            preview_error: None,
            preview_seq: 0,
            processing: false,
            process_total: 0,
            process_done: 0,
            last_output_dir: None,
            status: "就绪".to_string(),
            status_error: false,
            add_rule_kind: RuleKind::Field,
            add_rule_open: false,
            rule_name,
            rule_value,
            rule_error: None,
        }
    }

    pub fn new_with_files(files: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut app = Self::new(cx);
        if !files.is_empty() {
            app.add_paths(files, cx);
        }
        app
    }

    fn save_config(&self) {
        Config {
            style: self.style,
            rules: self.rules.clone(),
            strip_metadata: self.strip_metadata,
        }
        .save();
    }

    fn set_status(&mut self, status: impl Into<String>, error: bool) {
        self.status = status.into();
        self.status_error = error;
    }

    /// 规则或替换方式改变后，已完成的输出可能过期。
    fn mark_stale(&mut self) {
        for entry in &mut self.files {
            if matches!(entry.status, FileStatus::Done { .. }) {
                entry.stale = true;
            }
        }
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择需要脱敏的文档".into()),
        });
        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |this, cx| this.add_paths(paths, cx));
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                let _ = this.update(cx, |this, cx| {
                    this.set_status(format!("打开文件对话框失败：{error}"), true);
                    cx.notify();
                });
            }
            Err(error) => {
                let _ = this.update(cx, |this, cx| {
                    this.set_status(format!("文件选择已取消：{error}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        let mut added = 0usize;
        let mut first_new = None;
        let mut unsupported = 0usize;
        let mut duplicates = 0usize;
        for path in paths {
            if !path.is_file() {
                continue;
            }
            if !is_supported(&path) {
                unsupported += 1;
                continue;
            }
            if self.files.iter().any(|entry| entry.path == path) {
                duplicates += 1;
                continue;
            }
            if first_new.is_none() {
                first_new = Some(self.files.len());
            }
            self.files.push(FileEntry::new(path));
            added += 1;
        }

        if added > 0 {
            self.clip = None;
            self.clip_choices = Choices::default();
            self.selected = first_new;
            self.preview_show_original = false;
            self.set_status(format!("已加入 {added} 个文档"), false);
            self.refresh_preview(true, cx);
        } else if unsupported > 0 {
            self.set_status(
                "没有可处理的文档。支持 TXT、Markdown、CSV、JSON、HTML、Word、Excel、PPT。",
                true,
            );
            cx.notify();
        } else if duplicates > 0 {
            self.set_status("这些文档已经在队列中", false);
            cx.notify();
        }
    }

    fn clear_files(&mut self, cx: &mut Context<Self>) {
        if self.processing || self.files.is_empty() {
            return;
        }
        self.clip = None;
        self.restored = None;
        self.clip_choices = Choices::default();
        self.reports.clear();
        self.files.clear();
        self.choices.clear();
        self.numbers = Default::default();
        self.plan = Plan::default();
        self.selected = None;
        self.preview = None;
        self.preview_error = None;
        self.preview_loading = false;
        self.preview_show_original = false;
        self.preview_seq = self.preview_seq.wrapping_add(1);
        self.last_output_dir = None;
        self.set_status("队列已清空", false);
        cx.notify();
    }

    fn remove_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.processing || index >= self.files.len() {
            return;
        }
        let was_selected = self.selected == Some(index);
        self.choices.remove(&self.files.remove(index).path);
        if self.files.is_empty() {
            self.numbers = Default::default();
            self.reports.clear();
            self.plan = Plan::default();
            self.restored = None;
            self.clip = None;
            self.clip_choices = Choices::default();
            self.selected = None;
            self.preview = None;
            self.preview_error = None;
            self.preview_loading = false;
            self.preview_seq = self.preview_seq.wrapping_add(1);
            self.last_output_dir = None;
            self.set_status("队列已清空", false);
        } else if was_selected {
            let next = index.min(self.files.len() - 1);
            self.selected = Some(next);
            self.preview_show_original = false;
            self.set_status("已移除文档", false);
            self.refresh_preview(true, cx);
        } else {
            if let Some(selected) = self.selected {
                if selected > index {
                    self.selected = Some(selected - 1);
                }
            }
            self.set_status("已移除文档", false);
        }
        cx.notify();
    }

    fn select_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.files.len() {
            return;
        }
        if self.clip.is_none()
            && self.selected == Some(index)
            && (self.preview.is_some() || self.preview_loading)
        {
            return;
        }
        self.clip = None;
        self.clip_choices = Choices::default();
        self.selected = Some(index);
        self.preview_show_original = false;
        self.refresh_preview(true, cx);
    }

    /// 异步生成预览：防抖 + 世代号，避免连续操作时旧结果覆盖新结果。
    fn refresh_preview(&mut self, clear: bool, cx: &mut Context<Self>) {
        self.preview_seq = self.preview_seq.wrapping_add(1);
        let seq = self.preview_seq;
        self.preview_error = None;
        self.preview_loading = true;
        self.preview = None;
        self.restored = None;
        self.plan = Plan::default();
        if clear {
            self.cursor = 0;
            self.review = false;
        }
        let path = self
            .selected
            .and_then(|index| self.files.get(index))
            .map(|entry| entry.path.clone());
        let clip = self.clip.clone();
        let choices = if clip.is_some() {
            self.clip_choices.clone()
        } else if let Some(p) = &path {
            self.choices.entry(p.clone()).or_default().numbers = self.numbers.clone();
            self.choices[p].clone()
        } else {
            self.preview_loading = false;
            cx.notify();
            return;
        };
        let config = Config {
            rules: self.rules.clone(),
            style: self.style,
            strip_metadata: self.strip_metadata,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(PREVIEW_DEBOUNCE_MS))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(text) = clip {
                        let mut plan = Plan::default();
                        plan.choices = choices;
                        let r = crate::rules::apply(
                            &text,
                            &crate::rules::compile_rules(&config.rules),
                            config.style,
                            &mut plan,
                        );
                        plan.original = text;
                        plan.result = r.text;
                        Ok(plan)
                    } else {
                        scan(&path.unwrap(), None, &config, choices)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview_seq != seq {
                    return;
                }
                this.preview_loading = false;
                match result {
                    Ok(plan) => {
                        this.cursor = this.cursor.min(plan.findings.len().saturating_sub(1));
                        this.preview = Some(plan.preview());
                        this.plan = plan;
                        this.preview_error = None;
                    }
                    Err(error) => {
                        this.preview = None;
                        this.preview_error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_rule(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        if let Some(rule) = self.rules.get_mut(index) {
            rule.enabled = !rule.enabled;
            self.save_config();
            self.mark_stale();
            self.refresh_preview(false, cx);
        }
    }

    fn set_style(&mut self, style: MaskStyle, cx: &mut Context<Self>) {
        if self.processing || self.style == style {
            return;
        }
        self.style = style;
        self.save_config();
        self.mark_stale();
        self.refresh_preview(false, cx);
    }

    fn enable_all_rules(&mut self, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        if self.rules.iter().all(|rule| rule.enabled) {
            return;
        }
        for rule in &mut self.rules {
            rule.enabled = true;
        }
        self.save_config();
        self.mark_stale();
        self.set_status("已启用全部规则", false);
        self.refresh_preview(false, cx);
    }

    fn delete_rule(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        if self.rules.get(index).is_some_and(|rule| !rule.builtin) {
            self.rules.remove(index);
            self.save_config();
            self.mark_stale();
            self.set_status("已删除自定义规则", false);
            self.refresh_preview(false, cx);
        }
    }

    fn add_rule(&mut self, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        let name = self.rule_name.read(cx).value().to_string();
        let name = name.trim().to_string();
        let value = self.rule_value.read(cx).value().to_string();
        let value = value.trim().to_string();
        if value.is_empty() {
            self.rule_error = Some("请先填写字段、关键词或正则表达式".to_string());
            cx.notify();
            return;
        }

        let rule = match self.add_rule_kind {
            RuleKind::Field => {
                let fields: Vec<String> = value
                    .split([',', '，', ';', '；'])
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_string)
                    .collect();
                if fields.is_empty() {
                    self.rule_error = Some("请至少填写一个字段名".to_string());
                    cx.notify();
                    return;
                }
                let display_name = if name.is_empty() {
                    fields[0].clone()
                } else {
                    name
                };
                let detail = format!("匹配字段：{}", fields.join("、"));
                let token = fields[0].clone();
                Rule::custom(
                    new_custom_id(),
                    display_name,
                    detail,
                    token,
                    RuleSpec::Field { fields },
                )
            }
            RuleKind::Keyword => {
                let display_name = if name.is_empty() {
                    value.chars().take(12).collect()
                } else {
                    name
                };
                Rule::custom(
                    new_custom_id(),
                    display_name,
                    format!("原文包含：{value}"),
                    value.clone(),
                    RuleSpec::Keyword { text: value },
                )
            }
            RuleKind::Regex => {
                let display_name = if name.is_empty() {
                    "自定义正则".to_string()
                } else {
                    name
                };
                let detail = format!("正则：{}", truncate_text(&value, 40));
                Rule::custom(
                    new_custom_id(),
                    display_name,
                    detail,
                    "自定义".to_string(),
                    RuleSpec::Regex { pattern: value },
                )
            }
        };

        if let Err(error) = validate_rule(&rule) {
            self.rule_error = Some(error);
            cx.notify();
            return;
        }

        self.rules.push(rule);
        self.rule_error = None;
        self.add_rule_open = false;
        self.save_config();
        self.rule_name = cx.new(|cx| TextInput::new("规则名称（可选）", "", cx));
        self.rule_value = cx.new(|cx| TextInput::new("字段名 / 关键词 / 正则表达式", "", cx));
        self.mark_stale();
        self.set_status("自定义规则已添加", false);
        self.refresh_preview(false, cx);
    }

    fn copy_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else {
            return;
        };
        if let Some(text) = &self.restored {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            self.set_status("已复制还原后的原文", false);
            cx.notify();
            return;
        }
        let original = self.preview_show_original;
        let text = if original {
            preview.original.clone()
        } else {
            preview.redacted.clone()
        };
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_status(
            if original {
                "已复制原文预览"
            } else {
                "已复制脱敏预览"
            },
            false,
        );
        cx.notify();
    }

    /// 逐个文件在后台处理，每完成一个就把结果回填到对应条目。
    fn process_all(&mut self, cx: &mut Context<Self>) {
        if self.processing || self.files.is_empty() {
            return;
        }
        if self.clip.is_some() {
            return;
        }
        let numbers = self.numbers.clone();
        let decisions = self.choices.clone();
        self.reports.clear();
        self.processing = true;
        self.process_total = self.files.len();
        self.process_done = 0;
        self.status = "正在脱敏…".to_string();
        self.status_error = false;
        for entry in &mut self.files {
            entry.status = FileStatus::Processing;
            entry.stale = false;
        }
        cx.notify();

        let config = Config {
            style: self.style,
            rules: self.rules.clone(),
            strip_metadata: self.strip_metadata,
        };
        let jobs: Vec<(PathBuf, PathBuf)> = self
            .files
            .iter()
            .map(|entry| {
                let directory = entry
                    .path
                    .parent()
                    .map(|parent| parent.join("redacted"))
                    .unwrap_or_else(|| PathBuf::from("redacted"));
                (entry.path.clone(), directory)
            })
            .collect();

        cx.spawn(async move |this, cx| {
            for (input, directory) in jobs {
                let config = config.clone();
                let mut choices = decisions.get(&input).cloned().unwrap_or_default();
                choices.numbers = numbers.clone();
                let input_for_task = input.clone();
                let result = cx
                    .background_executor()
                    .spawn(
                        async move { redact_file(&input_for_task, &directory, &config, choices) },
                    )
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.process_done = (this.process_done + 1).min(this.process_total);
                    if let Some(entry) = this.files.iter_mut().find(|entry| entry.path == input) {
                        match result {
                            Ok(processed) => {
                                this.reports.push(format!(
                                    "文件 {}：{}",
                                    this.process_done, processed.report
                                ));
                                if let Some(parent) = processed.output.parent() {
                                    this.last_output_dir = Some(parent.to_path_buf());
                                }
                                entry.status = FileStatus::Done {
                                    output: processed.output,
                                    hits: processed.hits,
                                };
                                entry.stale = false;
                            }
                            Err(error) => {
                                this.reports
                                    .push(format!("文件 {}：处理失败", this.process_done));
                                entry.status = FileStatus::Failed(error);
                            }
                        }
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.processing = false;
                let done = this
                    .files
                    .iter()
                    .filter(|entry| matches!(entry.status, FileStatus::Done { .. }))
                    .count();
                let failed = this
                    .files
                    .iter()
                    .filter(|entry| matches!(entry.status, FileStatus::Failed(_)))
                    .count();
                let last_error = this.files.iter().find_map(|entry| match &entry.status {
                    FileStatus::Failed(error) => Some(error.clone()),
                    _ => None,
                });
                if failed == 0 {
                    this.set_status(format!("已输出 {done} 个文档 · 结构复检通过"), false);
                } else {
                    this.set_status(
                        format!(
                            "完成 {done} 个，失败 {failed} 个{}",
                            last_error
                                .as_deref()
                                .map(|error| format!("：{error}"))
                                .unwrap_or_default()
                        ),
                        true,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_output_dir(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = self.last_output_dir.clone() else {
            return;
        };
        cx.open_with_system(&directory);
    }

    fn selected_name(&self) -> Option<String> {
        self.selected
            .and_then(|index| self.files.get(index))
            .map(FileEntry::name)
    }

    fn output_hint(&self) -> String {
        if let Some(directory) = &self.last_output_dir {
            return shorten_path(&directory.display().to_string(), 44);
        }
        if let Some(parent) = self.files.first().and_then(|entry| entry.path.parent()) {
            return shorten_path(&format!("{}\\redacted", parent.display()), 44);
        }
        "每个文档旁生成 redacted 文件夹".to_string()
    }

    // ---------------------------------------------------------------------
    // 渲染：左侧文档队列
    // ---------------------------------------------------------------------

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let files = self.files.clone();
        let selected = self.selected;
        let mut rows = div().flex().flex_col().gap(px(2.));

        if files.is_empty() {
            rows = rows.child(
                div()
                    .mx(px(6.))
                    .mt(px(6.))
                    .px(px(10.))
                    .py(px(22.))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(0x40534B))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(0xB9B9B5))
                            .child("暂无文档"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0xA3B4AD))
                            .child("支持一次添加多个文件"),
                    ),
            );
        } else {
            for (index, file) in files.iter().enumerate() {
                let is_selected = selected == Some(index);
                let (status_text, status_color) = sidebar_status(file);
                let (tone_bg, tone_fg) = tone_colors(format_tone(&file.path));
                let name = file
                    .path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.name());

                let main = div()
                    .id(("file-main", index))
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.select_file(index, cx)))
                    .child(
                        div()
                            .flex_none()
                            .h(px(22.))
                            .min_w(px(34.))
                            .px(px(5.))
                            .rounded(px(4.))
                            .bg(rgb(tone_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(8.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(tone_fg))
                            .child(format_label(&file.path)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .line_height(px(18.))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if is_selected { 0xF2F2F0 } else { 0xD5D5D2 }))
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .line_height(px(16.))
                                    .text_size(px(11.5))
                                    .text_color(rgb(status_color))
                                    .truncate()
                                    .child(status_text),
                            ),
                    );

                let remove = div()
                    .id(("file-remove", index))
                    .size(px(20.))
                    .flex_none()
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(14.))
                    .text_color(rgb(0x7C7D80))
                    .hover(|style| style.bg(rgb(0x303136)).text_color(rgb(0xF2F2F0)))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_file(index, cx)))
                    .child("×");

                let row = div()
                    .id(("file-row", index))
                    .flex_none()
                    .h(px(50.))
                    .px(px(7.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .bg(rgb(if is_selected { SIDEBAR_ACTIVE } else { SIDEBAR }))
                    .hover(move |style| {
                        style.bg(rgb(if is_selected {
                            SIDEBAR_ACTIVE
                        } else {
                            SIDEBAR_HOVER
                        }))
                    })
                    .child(main)
                    .child(remove);

                rows = rows.child(row);
            }
        }

        let clear_link = if files.is_empty() {
            None
        } else {
            Some(
                div()
                    .id("clear-files")
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(rgb(0x7C7D80))
                    .hover(|style| style.text_color(rgb(0xE8E8E6)))
                    .on_click(cx.listener(|this, _, _, cx| this.clear_files(cx)))
                    .child("清空"),
            )
        };

        div()
            .w(px(236.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(SIDEBAR))
            .text_color(rgb(SIDEBAR_TEXT))
            .child(
                div()
                    .h(px(48.))
                    .flex_none()
                    .window_control_area(WindowControlArea::Drag)
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .border_b_1()
                    .border_color(rgb(SIDEBAR_LINE))
                    .child(
                        div()
                            .size(px(27.))
                            .rounded(px(7.))
                            .bg(rgb(ACCENT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(PAPER))
                            .child("净"),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(APP_NAME),
                    ),
            )
            .child(
                div()
                    .px(px(15.))
                    .pt(px(12.))
                    .pb(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(SIDEBAR_MUTED))
                            .child(format!("文档队列   {}", files.len())),
                    )
                    .when_some(clear_link, |this, link| this.child(link)),
            )
            .child(
                div()
                    .id("file-list")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(8.))
                    .child(rows),
            )
            .child(
                div()
                    .p(px(10.))
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(rgb(SIDEBAR_LINE))
                    .child(
                        div()
                            .id("add-files")
                            .h(px(34.))
                            .w_full()
                            .rounded(px(7.))
                            .bg(rgb(0x293A35))
                            .border_1()
                            .border_color(rgb(0x3B4E47))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.))
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xE8E8E6))
                            .hover(|style| style.bg(rgb(0x2D2E33)))
                            .active(|style| style.bg(rgb(0x34353B)))
                            .on_click(cx.listener(|this, _, _, cx| this.choose_files(cx)))
                            .child("＋ 添加文档"),
                    ),
            )
    }

    // ---------------------------------------------------------------------
    // 渲染：中间预览区
    // ---------------------------------------------------------------------

    fn action(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .rounded(px(5.))
            .bg(rgb(PAPER))
            .text_color(rgb(INK_SOFT))
            .text_size(px(13.))
            .px(px(10.))
            .py(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(ACCENT_SOFT)).text_color(rgb(ACCENT_INK)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.command(id, cx)))
    }
    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.)).px(px(14.)).pt(px(10.));
        if self.clip.is_some() {
            row = row
                .child(self.action("back", "返回文档", cx))
                .child(self.action("toggle", "原文 / 结果", cx))
                .when(self.restored.is_none(), |d| {
                    d.child(self.action("copy", "复制结果", cx))
                });
        }

        if !self.reports.is_empty() && !self.processing && self.clip.is_none() {
            row = row.child(self.action("report", "复制批次报告", cx));
        }
        if self.preview.is_some() && self.restored.is_none() {
            row = row.child(self.action("manual", "补遮剪贴板词", cx));
            if !self.plan.choices.manual.is_empty() {
                row = row.child(self.action("unmanual", "清除补遮", cx));
            }
        }
        if !self.plan.findings.is_empty() && self.restored.is_none() {
            row = row.child(self.action(
                "review",
                if self.review {
                    "收起审阅"
                } else {
                    "逐项审阅"
                },
                cx,
            ));
        }
        if !self.plan.reverse.is_empty() && self.restored.is_none() {
            row = row.child(self.action("restore", "还原剪贴板文本", cx));
        }
        if self.restored.is_some() {
            row = row
                .child(self.action("dismiss", "退出还原", cx))
                .child(self.action("copy", "复制还原原文", cx));
        } else if self.clip.is_some() {
            row = row.child(self.action("clear-text", "清空", cx));
        }
        row
    }
    fn review_panel(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.plan.findings[self.cursor];
        let mut panel = div()
            .mt(px(12.))
            .rounded(px(8.))
            .bg(rgb(CANVAS))
            .p(px(12.))
            .text_size(px(14.))
            .child(format!(
                "{} / {}   {}   {}",
                self.cursor + 1,
                self.plan.findings.len(),
                f.label,
                if f.ignored { "已忽略" } else { "将替换" }
            ))
            .child(div().my(px(8.)).text_color(rgb(ACCENT_INK)).child(format!(
                "{}   →   {}",
                truncate_text(&f.value, 100),
                if f.result.is_empty() {
                    "删除".into()
                } else {
                    truncate_text(&f.result, 100)
                }
            )));
        if !f.context.is_empty() {
            panel = panel.child(
                div()
                    .mb(px(8.))
                    .text_color(rgb(INK_SOFT))
                    .child(f.context.clone()),
            );
        }
        let mut bar = div().flex().flex_wrap().gap(px(6.));
        for (id, label) in [
            ("prev", "上一处"),
            ("next", "下一处"),
            (
                "one",
                if f.ignored {
                    "恢复替换"
                } else {
                    "忽略本次"
                },
            ),
            ("all", "忽略同值"),
            ("reset", "重置忽略"),
        ] {
            bar = bar.child(self.action(id, label, cx));
        }
        panel = panel.child(bar);
        panel
    }
    fn command(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.processing {
            return;
        }
        match id {
            "report" => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("净文 · 上次导出（按处理顺序）\n{}\n复检范围：文件可读性、支持格式结构、未豁免的六字符及以上已命中原值。",self.reports.join("\n"))));
                self.set_status("已复制批次报告", false);
            }
            "paste" | "restore" => {
                let Some(text) = cx
                    .read_from_clipboard()
                    .and_then(|c| c.text())
                    .filter(|s| !s.is_empty())
                else {
                    self.set_status("剪贴板没有文本", true);
                    cx.notify();
                    return;
                };
                if id == "restore" {
                    if self.plan.reverse.is_empty() {
                        return;
                    }
                    self.restored = Some(self.plan.restore(&text));
                    self.review = false;
                } else {
                    self.clip = Some(text);
                    self.clip_choices = Choices::default();
                    self.preview_show_original = false;
                    self.refresh_preview(true, cx);
                }
            }
            "back" | "clear-text" => {
                self.clip = None;
                self.clip_choices = Choices::default();
                self.preview_show_original = false;
                self.refresh_preview(true, cx);
            }
            "dismiss" => self.restored = None,
            "toggle" => {
                self.restored = None;
                self.preview_show_original = !self.preview_show_original;
            }
            "copy" => {
                if !self.preview_loading {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.restored
                            .clone()
                            .unwrap_or_else(|| self.plan.result.clone()),
                    ));
                }
            }
            "review" => {
                self.restored = None;
                self.review = !self.review;
            }
            "prev" | "next" => {
                let n = self.plan.findings.len();
                if n > 0 {
                    self.cursor = (self.cursor + if id == "prev" { n - 1 } else { 1 }) % n;
                }
            }
            "manual" | "unmanual" => {
                let value = cx
                    .read_from_clipboard()
                    .and_then(|c| c.text())
                    .unwrap_or_default();
                let choices = if self.clip.is_some() {
                    &mut self.clip_choices
                } else if let Some(file) = self.selected.and_then(|i| self.files.get(i)) {
                    self.choices.entry(file.path.clone()).or_default()
                } else {
                    return;
                };
                if id == "unmanual" {
                    choices.manual.clear()
                } else if !value.trim().is_empty() && value.len() <= 2048 {
                    choices.manual.insert(value.trim().to_owned());
                } else {
                    self.set_status("请先复制一个不超过 2048 字节的词", true);
                    cx.notify();
                    return;
                }
                choices.once.clear();
                choices.all.clear();
                self.mark_stale();
                self.refresh_preview(false, cx);
            }
            "one" | "all" | "reset" => {
                let Some(f) = self.plan.findings.get(self.cursor) else {
                    return;
                };
                let choices = if self.clip.is_some() {
                    &mut self.clip_choices
                } else if let Some(file) = self.selected.and_then(|i| self.files.get(i)) {
                    self.choices.entry(file.path.clone()).or_default()
                } else {
                    return;
                };
                let value = f.value.clone();
                if id == "reset" {
                    choices.all.clear();
                    choices.once.clear();
                } else if id == "all" {
                    choices.all.insert(value);
                } else if f.ignored {
                    choices.all.remove(&value);
                    choices.once.remove(&(self.cursor, value));
                } else {
                    choices.once.insert((self.cursor, value));
                }
                self.mark_stale();
                self.refresh_preview(false, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn render_main(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(48.))
                    .items_center()
                    .bg(rgb(PAPER))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .pl(px(20.))
                            .flex()
                            .items_center()
                            .window_control_area(WindowControlArea::Drag)
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.clip.is_some() {
                                "文本脱敏"
                            } else {
                                "文档脱敏"
                            }),
                    )
                    .child(self.action("paste", "粘贴文本   Ctrl+V", cx))
                    .child(
                        div()
                            .w(px(10.))
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
            .when(
                self.clip.is_some() || self.preview.is_some() || !self.reports.is_empty(),
                |d| d.child(self.toolbar(cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .p(px(14.))
                    .flex()
                    .child(self.render_card(cx)),
            )
            .when(
                self.clip.is_none() && (!self.files.is_empty() || self.status_error),
                |d| d.child(self.render_status_bar(cx)),
            )
    }

    fn render_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = div()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(LINE))
            .shadow(vec![
                BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.05)).blur_radius(px(3.)),
                BoxShadow::new(px(0.), px(8.), hsla(0., 0., 0., 0.04)).blur_radius(px(20.)),
            ])
            .overflow_hidden();

        if self.clip.is_some() {
            return card.child(self.render_body(cx));
        }
        match self.selected.and_then(|index| self.files.get(index)) {
            Some(entry) => {
                card = card
                    .child(self.render_document_header(cx, entry))
                    .child(self.render_body(cx));
            }
            None => {
                card = card.child(self.render_empty(cx));
            }
        }
        card
    }

    fn render_document_header(&self, cx: &mut Context<Self>, entry: &FileEntry) -> Div {
        let (badge_bg, badge_fg) = tone_colors_light(format_tone(&entry.path));
        let name = shorten_name(&entry.name(), 34);
        let hits_text = match self.preview.as_ref().map(|preview| preview.hits) {
            Some(0) => "当前规则未命中".to_string(),
            Some(count) => format!("{count} 处命中"),
            None => "—".to_string(),
        };
        let meta = if self.preview_loading {
            if self.preview.is_some() {
                format!("{} · {} · 更新中…", human_size(entry.size), hits_text)
            } else {
                format!("{} · 读取中…", human_size(entry.size))
            }
        } else {
            format!("{} · {}", human_size(entry.size), hits_text)
        };
        let show_original = self.preview_show_original;
        let can_copy = self.preview.is_some();

        let tabs =
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(2.))
                .rounded(px(7.))
                .bg(rgb(0xF1F1EF))
                .children([("脱敏", false), ("原文", true)].into_iter().map(
                    |(label, original)| {
                        let active = show_original == original;
                        div()
                            .id(if original {
                                "preview-original"
                            } else {
                                "preview-redacted"
                            })
                            .h(px(24.))
                            .px(px(9.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(rgb(if active { INK } else { INK_SOFT }))
                            .when(active, |this| {
                                this.bg(rgb(PAPER)).shadow(vec![
                                    BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.08))
                                        .blur_radius(px(2.)),
                                ])
                            })
                            .hover(|style| style.text_color(rgb(INK)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.restored = None;
                                cx.notify();
                                if this.preview_show_original != original {
                                    this.preview_show_original = original;
                                    cx.notify();
                                }
                            }))
                            .child(label)
                    },
                ));

        let copy = div()
            .id("copy-preview")
            .h(px(28.))
            .px(px(9.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(INK_SOFT))
            .when(can_copy, |this| {
                this.cursor_pointer()
                    .hover(|style| style.bg(rgb(0xF4F4F2)).text_color(rgb(INK)))
                    .active(|style| style.bg(rgb(0xECECEA)))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_preview(cx)))
            })
            .when(!can_copy, |this| this.opacity(0.4))
            .child("复制");

        div()
            .h(px(48.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .child(
                div()
                    .h(px(20.))
                    .min_w(px(32.))
                    .px(px(5.))
                    .flex_none()
                    .rounded(px(4.))
                    .bg(rgb(badge_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(8.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(badge_fg))
                    .child(format_label(&entry.path)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(INK))
                            .overflow_hidden()
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED))
                            .overflow_hidden()
                            .child(meta),
                    ),
            )
            .child(tabs)
            .child(copy)
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.preview_error {
            return div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(
                    div()
                        .max_w(px(400.))
                        .p(px(16.))
                        .rounded(px(8.))
                        .bg(rgb(ERR_SOFT))
                        .border_1()
                        .border_color(rgb(0xF0D2CC))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(ERR))
                                .child("无法预览这个文档"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(rgb(0x8A4A41))
                                .child(error.clone()),
                        ),
                )
                .into_any_element();
        }

        let Some(preview) = &self.preview else {
            return div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(MUTED))
                        .child("正在读取文档…"),
                )
                .into_any_element();
        };

        let text = if let Some(t) = &self.restored {
            t
        } else if self.preview_show_original {
            &preview.original
        } else {
            &preview.redacted
        };
        let text = if text.trim().is_empty() {
            "（文档没有可预览的文本）".to_string()
        } else {
            text.clone()
        };

        let mut chips = div().flex().flex_wrap().items_center().gap(px(6.));
        if self.restored.is_some() {
            chips = chips.child(pill("还原结果 · 含敏感原文".into(), WARN_SOFT, INK));
        } else if preview.stats.is_empty() {
            chips = chips.child(pill("当前规则未命中".into(), OK_SOFT, OK));
        } else {
            for (index, stat) in preview.stats.iter().enumerate() {
                let label = stat.label.clone();
                chips = chips.child(
                    pill(
                        format!("{} · {}", stat.label, stat.count),
                        ACCENT_SOFT,
                        ACCENT_INK,
                    )
                    .id(("stat", index))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(i) = this
                            .plan
                            .findings
                            .iter()
                            .position(|f| !f.ignored && f.label == label)
                        {
                            this.cursor = i;
                            this.review = true;
                            cx.notify();
                        }
                    })),
                );
            }
        }
        if preview.truncated && self.restored.is_none() {
            chips = chips.child(pill("预览已截断".into(), WARN_SOFT, 0x8A6A3D));
        }

        let mut body = div()
            .id("preview-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(22.))
            .py(px(16.))
            .child(chips);
        if let Some(note) = &preview.note {
            body = body.child(
                div()
                    .mt(px(6.))
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(rgb(MUTED))
                    .child(note.clone()),
            );
        }
        if self.clip.is_some() {
            body = body.child(
                div()
                    .text_size(px(13.))
                    .mt(px(8.))
                    .text_color(rgb(INK_SOFT))
                    .child(if self.restored.is_some() {
                        "还原文本"
                    } else if self.preview_show_original {
                        "剪贴板 · 原文"
                    } else {
                        "剪贴板 · 脱敏结果"
                    }),
            );
        }
        if self.review && !self.plan.findings.is_empty() {
            body = body.child(self.review_panel(cx));
        }
        let mut ranges = Vec::new();
        let mut offset = 0;
        if self.restored.is_none() {
            for (i_f, f) in self.plan.findings.iter().enumerate() {
                let value = if self.preview_show_original {
                    &f.value
                } else {
                    &f.result
                };
                if value.is_empty() {
                    continue;
                }
                let Some(i) = text[offset..].find(value) else {
                    break;
                };
                let start = offset + i;
                offset = start + value.len();
                ranges.push((
                    start..offset,
                    gpui::HighlightStyle {
                        background_color: Some(
                            rgb(if self.review && i_f == self.cursor {
                                0xFFCA85
                            } else if f.ignored {
                                WARN_SOFT
                            } else {
                                match f.label.as_str() {
                                    "姓名" | "联系人" => 0xFBEAE6,
                                    "电话" => 0xDCEBFF,
                                    "单位" | "公司" => 0xDDF6E7,
                                    _ => 0xEAE3FF,
                                }
                            })
                            .into(),
                        ),
                        ..Default::default()
                    },
                ))
            }
        }
        body.child(
            div()
                .mt(px(12.))
                .w_full()
                .max_w(px(810.))
                .text_size(px(15.))
                .line_height(px(24.))
                .text_color(rgb(INK))
                .child(gpui::StyledText::new(text).with_highlights(ranges)),
        )
        .into_any_element()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(chrome::illustration())
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("拖入文档，开始脱敏"),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(INK_SOFT))
                    .child("在本机识别敏感信息，保留原文件"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .mt(px(12.))
                    .gap(px(10.))
                    .child(
                        div()
                            .id("empty-choose")
                            .h(px(38.))
                            .px(px(20.))
                            .rounded(px(7.))
                            .bg(rgb(ACCENT))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(PAPER))
                            .hover(|s| s.bg(rgb(ACCENT_HOVER)))
                            .on_click(cx.listener(|this, _, _, cx| this.choose_files(cx)))
                            .child("选择文档"),
                    )
                    .child(
                        div()
                            .id("empty-paste")
                            .h(px(38.))
                            .px(px(20.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(LINE))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(14.))
                            .hover(|s| s.bg(rgb(CANVAS)))
                            .on_click(cx.listener(|this, _, _, cx| this.command("paste", cx)))
                            .child("粘贴文本"),
                    ),
            )
            .child(
                div()
                    .mt(px(9.))
                    .text_size(px(13.))
                    .text_color(rgb(MUTED))
                    .child("支持 Word、Excel、PPT、CSV 和纯文本等格式"),
            )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> Div {
        let dot_color = if self.processing {
            ACCENT
        } else if self.status_error {
            ERR
        } else if self.files.is_empty() {
            0xC6C5C0
        } else {
            OK
        };
        let status_text = if self.processing {
            format!("正在脱敏 {}/{}", self.process_done, self.process_total)
        } else {
            self.status.clone()
        };
        let output = if self.files.is_empty() {
            None
        } else {
            Some(self.output_hint())
        };

        let open_button = self.last_output_dir.as_ref().map(|_| {
            div()
                .id("open-output")
                .h(px(28.))
                .px(px(10.))
                .flex_none()
                .rounded(px(6.))
                .bg(rgb(PAPER))
                .border_1()
                .border_color(rgb(LINE))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(INK_SOFT))
                .hover(|style| style.bg(rgb(0xF7F7F5)).text_color(rgb(INK)))
                .active(|style| style.bg(rgb(0xEFEFED)))
                .on_click(cx.listener(|this, _, _, cx| this.open_output_dir(cx)))
                .child("打开输出目录")
        });

        let can_process = !self.files.is_empty() && !self.processing;
        let label = if self.processing {
            format!("处理中 {}/{}", self.process_done, self.process_total)
        } else {
            "开始脱敏".to_string()
        };
        let mut primary = div()
            .id("process-all")
            .h(px(36.))
            .px(px(14.))
            .flex_none()
            .rounded(px(7.))
            .bg(rgb(ACCENT))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(0xFFFFFF))
            .shadow(vec![
                BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.12)).blur_radius(px(2.)),
            ])
            .child(label);
        if can_process {
            primary = primary
                .cursor_pointer()
                .hover(|style| style.bg(rgb(ACCENT_HOVER)))
                .active(|style| style.bg(rgb(ACCENT_ACTIVE)))
                .on_click(cx.listener(|this, _, _, cx| this.process_all(cx)));
        } else if self.processing {
            primary = primary.opacity(0.72);
        } else {
            primary = primary.opacity(0.4);
        }

        div()
            .h(px(56.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .bg(rgb(PAPER))
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .size(px(6.))
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(dot_color)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if self.status_error { ERR } else { INK_SOFT }))
                            .overflow_hidden()
                            .child(status_text),
                    )
                    .when_some(output, |this, output| {
                        this.child(
                            div()
                                .size(px(2.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(0xD2D1CC)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(MUTED))
                                .overflow_hidden()
                                .child(format!("输出至 {output}")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when_some(open_button, |this, button| this.child(button))
                    .child(primary),
            )
    }

    // ---------------------------------------------------------------------
    // 渲染：右侧规则面板
    // ---------------------------------------------------------------------

    fn render_rules(&self, maximized: bool, cx: &mut Context<Self>) -> Div {
        div()
            .w(px(304.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .h(px(48.))
                    .flex_none()
                    .flex()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag)
                            .flex()
                            .items_center()
                            .pl(px(18.))
                            .gap(px(7.))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(OK)))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgb(INK_SOFT))
                                    .child("本地处理"),
                            ),
                    )
                    .child(chrome::controls(maximized)),
            )
            .child(
                div()
                    .px(px(16.))
                    .pt(px(13.))
                    .pb(px(11.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .border_b_1()
                    .border_color(rgb(LINE_SOFT))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(INK))
                                    .child(format!(
                                        "脱敏规则   {} / {}",
                                        self.rules.iter().filter(|r| r.enabled).count(),
                                        self.rules.len()
                                    )),
                            )
                            .child(
                                div()
                                    .id("enable-all")
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(rgb(ACCENT_INK))
                                    .hover(|style| style.text_color(rgb(ACCENT)))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.enable_all_rules(cx)),
                                    )
                                    .child("全部启用"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(MUTED))
                                    .child("替换方式"),
                            )
                            .child(self.render_style_tabs(cx))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(MUTED))
                                    .child(self.style.description()),
                            ),
                    ),
            )
            .child(
                div()
                    .id("rule-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px(px(8.))
                    .py(px(4.))
                    .child(self.render_rule_list(cx))
                    .child(self.render_add_rule(cx)),
            )
            .child(self.render_metadata_row(cx))
    }

    fn render_style_tabs(&self, cx: &mut Context<Self>) -> Div {
        let styles = [
            MaskStyle::Tag,
            MaskStyle::Number,
            MaskStyle::Star,
            MaskStyle::Remove,
        ];
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(7.))
            .bg(rgb(0xF2F2F0))
            .children(styles.into_iter().map(|style| {
                let active = self.style == style;
                div()
                    .id(("style-tab", style as usize))
                    .flex_1()
                    .h(px(26.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active { INK } else { INK_SOFT }))
                    .when(active, |this| {
                        this.bg(rgb(PAPER)).shadow(vec![
                            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.08))
                                .blur_radius(px(2.)),
                        ])
                    })
                    .hover(|style| style.text_color(rgb(INK)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_style(style, cx)))
                    .child(style_tab(style))
            }))
    }

    fn render_rule_list(&self, cx: &mut Context<Self>) -> Div {
        let rules = self.rules.clone();
        let mut list = div().flex().flex_col().gap(px(1.)).py(px(4.));
        let mut ordered: Vec<_> = rules.iter().enumerate().collect();
        let group = |rule: &crate::model::Rule| {
            if !rule.builtin {
                2
            } else if matches!(
                rule.id.as_str(),
                "email" | "ipv4" | "api-key" | "secret-field"
            ) {
                1
            } else {
                0
            }
        };
        ordered.sort_by_key(|(_, rule)| group(rule));
        let mut previous = None;
        for (index, rule) in ordered {
            let section = group(rule);
            if previous != Some(section) {
                previous = Some(section);
                list = list.child(
                    div()
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(3.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ACCENT_INK))
                        .child(["个人与单位", "网络与凭证", "自定义规则"][section]),
                );
            }
            let enabled = rule.enabled;
            let checkbox = div()
                .size(px(15.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(if enabled { ACCENT } else { 0xCFCDC7 }))
                .bg(rgb(if enabled { ACCENT } else { PAPER }))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(9.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xFFFFFF))
                        .child(if enabled { "✓" } else { "" }),
                );

            let toggle = div()
                .id(("rule-toggle", index))
                .flex_1()
                .min_w(px(0.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_rule(index, cx)))
                .child(checkbox)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(if enabled { INK } else { 0x8E8E8A }))
                                        .truncate()
                                        .child(rule.name.clone()),
                                )
                                .when(!rule.builtin, |this| {
                                    this.child(
                                        div()
                                            .flex_none()
                                            .px(px(4.))
                                            .py(px(1.))
                                            .rounded(px(3.))
                                            .bg(rgb(ACCENT_SOFT))
                                            .text_size(px(8.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(ACCENT_INK))
                                            .child("自定义"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(if enabled { MUTED } else { 0xB0AFAB }))
                                .truncate()
                                .child(rule.detail.clone()),
                        ),
                );

            let row = div()
                .id(("rule-row", index))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .hover(|style| style.bg(rgb(0xF7F7F5)))
                .child(toggle);

            let row = if rule.builtin {
                row
            } else {
                row.child(
                    div()
                        .id(("rule-delete", index))
                        .size(px(20.))
                        .flex_none()
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(14.))
                        .text_color(rgb(0xB0AFAB))
                        .hover(|style| style.bg(rgb(ERR_SOFT)).text_color(rgb(ERR)))
                        .on_click(cx.listener(move |this, _, _, cx| this.delete_rule(index, cx)))
                        .child("×"),
                )
            };
            list = list.child(row);
        }
        list
    }

    fn render_add_rule(&self, cx: &mut Context<Self>) -> Div {
        let kind = self.add_rule_kind;
        let open = self.add_rule_open;

        let toggle = div()
            .id("toggle-add-rule")
            .mt(px(6.))
            .pt(px(8.))
            .border_t_1()
            .border_color(rgb(LINE_SOFT))
            .h(px(32.))
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0xF7F7F5)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.add_rule_open = !this.add_rule_open;
                this.rule_error = None;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(INK))
                    .child(if open { "－" } else { "＋" })
                    .child("添加自定义规则"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(MUTED))
                    .child(if open { "收起" } else { "展开" }),
            );

        let mut section = div().px(px(6.)).pb(px(8.)).child(toggle);
        if open {
            let seg = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(2.))
                .rounded(px(6.))
                .bg(rgb(0xF2F2F0))
                .children(
                    [RuleKind::Field, RuleKind::Keyword, RuleKind::Regex]
                        .into_iter()
                        .map(|option| {
                            let active = kind == option;
                            div()
                                .id(("rule-kind", option as usize))
                                .flex_1()
                                .h(px(24.))
                                .rounded(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(if active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(rgb(if active { INK } else { INK_SOFT }))
                                .when(active, |this| {
                                    this.bg(rgb(PAPER)).shadow(vec![
                                        BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.08))
                                            .blur_radius(px(2.)),
                                    ])
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_rule_kind = option;
                                    this.rule_error = None;
                                    cx.notify();
                                }))
                                .child(option.label())
                        }),
                );

            let add_button = div()
                .id("add-rule")
                .mt(px(2.))
                .h(px(32.))
                .w_full()
                .rounded(px(7.))
                .bg(rgb(INK))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xFFFFFF))
                .hover(|style| style.bg(rgb(0x2A2B2F)))
                .active(|style| style.bg(rgb(0x34353B)))
                .on_click(cx.listener(|this, _, _, cx| this.add_rule(cx)))
                .child("添加规则");

            let form = div()
                .mt(px(8.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(seg)
                .child(self.rule_name.clone())
                .child(self.rule_value.clone())
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(15.))
                        .text_color(rgb(MUTED))
                        .child(kind.hint()),
                )
                .when_some(self.rule_error.clone(), |this, error| {
                    this.child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(15.))
                            .text_color(rgb(ERR))
                            .child(error),
                    )
                })
                .child(add_button);

            section = section.child(form);
        }
        section
    }

    fn render_metadata_row(&self, cx: &mut Context<Self>) -> Div {
        let on = self.strip_metadata;
        div()
            .px(px(14.))
            .py(px(10.))
            .flex_none()
            .border_t_1()
            .border_color(rgb(LINE_SOFT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(INK))
                            .child("清除文档元数据"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED))
                            .child("作者、公司、修改时间等"),
                    ),
            )
            .child(
                div()
                    .id("toggle-metadata")
                    .w(px(32.))
                    .h(px(18.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(if on { ACCENT } else { 0xD5D3CE }))
                    .flex()
                    .items_center()
                    .px(px(2.))
                    .when(on, |this| this.justify_end())
                    .when(!on, |this| this.justify_start())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.processing {
                            return;
                        }
                        this.strip_metadata = !this.strip_metadata;
                        this.save_config();
                        this.mark_stale();
                        this.refresh_preview(false, cx);
                    }))
                    .child(
                        div()
                            .size(px(14.))
                            .rounded_full()
                            .bg(rgb(0xFFFFFF))
                            .shadow(vec![
                                BoxShadow::new(px(0.), px(1.), hsla(0., 0., 0., 0.16))
                                    .blur_radius(px(1.5)),
                            ]),
                    ),
            )
    }
}

impl Render for JingwenApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(INK))
            .bg(rgb(CANVAS))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_paths(paths.paths().to_vec(), cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let modifiers = event.keystroke.modifiers;
                if !modifiers.control && !modifiers.platform {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if key.eq_ignore_ascii_case("v") && !this.add_rule_open {
                    this.command("paste", cx);
                    cx.stop_propagation();
                } else if key.eq_ignore_ascii_case("o") {
                    this.choose_files(cx);
                    cx.stop_propagation();
                } else if key.eq_ignore_ascii_case("enter") {
                    this.process_all(cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.render_sidebar(cx))
            .child(self.render_main(cx))
            .child(self.render_rules(window.is_maximized(), cx))
    }
}

fn style_tab(style: MaskStyle) -> &'static str {
    match style {
        MaskStyle::Tag => "标签",
        MaskStyle::Number => "编号",
        MaskStyle::Star => "圆点",
        MaskStyle::Remove => "删除",
    }
}

/// 侧栏深色底上的文件类型色块。
fn tone_colors(tone: FormatTone) -> (u32, u32) {
    match tone {
        FormatTone::Blue => (0x1F3242, 0x8FC1E3),
        FormatTone::Green => (0x1E3529, 0x8FD1A8),
        FormatTone::Orange => (0x3A2D1F, 0xE8B887),
        FormatTone::Purple => (0x30283C, 0xBFAAE0),
        FormatTone::Neutral => (0x2A2B2F, 0xB9B9B6),
    }
}

/// 白色文档卡片上的文件类型色块。
fn tone_colors_light(tone: FormatTone) -> (u32, u32) {
    match tone {
        FormatTone::Blue => (0xE8F0F6, 0x2F6183),
        FormatTone::Green => (0xE7F2EA, 0x2F7452),
        FormatTone::Orange => (0xF8EDE0, 0x9A5E2E),
        FormatTone::Purple => (0xEFEBF5, 0x654C80),
        FormatTone::Neutral => (0xEFEEEB, 0x6B6A64),
    }
}

fn pill(label: String, bg: u32, fg: u32) -> Div {
    div()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(rgb(bg))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .child(label)
}

fn sidebar_status(entry: &FileEntry) -> (String, u32) {
    match &entry.status {
        FileStatus::Pending => (human_size(entry.size), SIDEBAR_MUTED),
        FileStatus::Processing => ("处理中…".to_string(), 0xE8B26A),
        FileStatus::Failed(error) => (format!("失败：{}", truncate_text(error, 20)), 0xE28B7C),
        FileStatus::Done { hits, .. } => {
            if entry.stale {
                if *hits == 0 {
                    ("已输出 · 需重跑".to_string(), 0xD9A25A)
                } else {
                    (format!("已输出 · {hits} 处 · 需重跑"), 0xD9A25A)
                }
            } else if *hits == 0 {
                ("已输出 · 未命中".to_string(), 0x7FCCA0)
            } else {
                (format!("已输出 · {hits} 处"), 0x7FCCA0)
            }
        }
    }
}

fn shorten_name(name: &str, max: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max {
        return name.to_string();
    }
    let head: String = chars.iter().take(max.saturating_sub(9)).collect();
    let tail: String = chars.iter().skip(chars.len().saturating_sub(8)).collect();
    format!("{head}…{tail}")
}

fn shorten_path(path: &str, max: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max {
        return path.to_string();
    }
    let tail: String = chars
        .iter()
        .skip(chars.len().saturating_sub(max.saturating_sub(2)))
        .collect();
    format!("…{tail}")
}

fn truncate_text(text: &str, max: usize) -> String {
    let mut result: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        result.push('…');
    }
    result
}
