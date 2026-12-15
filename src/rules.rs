use crate::plan::Plan;

use regex::{Captures, Regex, RegexBuilder};

use crate::model::{HitCount, MaskStyle, Rule, RuleSpec};

#[derive(Clone, Debug)]
pub struct Hit {
    pub rule_id: String,
    pub label: String,
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Clone, Debug, Default)]
pub struct Redaction {
    pub text: String,
    pub hits: Vec<Hit>,
}

impl Redaction {
    pub fn stats(&self) -> Vec<HitCount> {
        let mut stats: Vec<HitCount> = Vec::new();
        for hit in &self.hits {
            if let Some(entry) = stats.iter_mut().find(|entry| entry.label == hit.label) {
                entry.count += 1;
            } else {
                stats.push(HitCount {
                    label: hit.label.clone(),
                    count: 1,
                });
            }
        }
        stats
    }
}

struct RuleMatcher {
    regex: Regex,
    label: String,
    field: bool,
}

pub struct CompiledRule {
    rule: Rule,
    matchers: Vec<RuleMatcher>,
}

pub fn compile_rules(rules: &[Rule]) -> Vec<CompiledRule> {
    rules
        .iter()
        .filter(|rule| rule.enabled)
        .filter_map(|rule| compile_rule(rule).ok())
        .collect()
}

pub fn compile_rule(rule: &Rule) -> Result<CompiledRule, String> {
    let matchers = match &rule.spec {
        RuleSpec::Regex { pattern } => {
            let regex = RegexBuilder::new(pattern)
                .multi_line(true)
                .build()
                .map_err(|error| format!("正则表达式无效：{error}"))?;
            vec![RuleMatcher {
                regex,
                label: rule.token.clone(),
                field: false,
            }]
        }
        RuleSpec::Keyword { text } => {
            if text.trim().is_empty() {
                return Err("关键词不能为空".to_string());
            }
            let regex = RegexBuilder::new(&regex::escape(text.trim()))
                .multi_line(true)
                .case_insensitive(true)
                .build()
                .map_err(|error| format!("关键词规则无效：{error}"))?;
            vec![RuleMatcher {
                regex,
                label: "关键词".into(),
                field: false,
            }]
        }
        RuleSpec::Field { fields } => {
            let mut matchers = Vec::new();
            let mut fields: Vec<&String> = fields
                .iter()
                .filter(|field| !field.trim().is_empty())
                .collect();
            fields.sort_by_key(|field| std::cmp::Reverse(field.chars().count()));
            for field in fields {
                let pattern = field_pattern(field);
                let regex = RegexBuilder::new(&pattern)
                    .multi_line(true)
                    .case_insensitive(true)
                    .build()
                    .map_err(|error| format!("字段规则无效：{error}"))?;
                matchers.push(RuleMatcher {
                    regex,
                    label: field.trim().to_string(),
                    field: true,
                });
            }
            if matchers.is_empty() {
                return Err("请至少填写一个字段名".to_string());
            }
            matchers
        }
    };
    Ok(CompiledRule {
        rule: rule.clone(),
        matchers,
    })
}

pub fn validate_rule(rule: &Rule) -> Result<(), String> {
    compile_rule(rule).map(|_| ())
}

fn field_pattern(field: &str) -> String {
    let field = regex::escape(field.trim());
    format!(
        r#"(?:["'「『])?(?:{field})(?:[（(][^）)\r\n]{{0,16}}[）)])?(?:["'」』])?\s*[:：=]\s*(?:"([^"\r\n]*)"|'([^'\r\n]*)'|“([^”\r\n]*)”|([^\r\n,，;；|}}\]"'”\t\u{{3000}}]+))"#
    )
}

fn trim_field_range(text: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end {
        let Some(ch) = text[start..].chars().next() else {
            break;
        };
        if ch.is_whitespace() || ch == '\u{3000}' {
            start += ch.len_utf8();
        } else {
            break;
        }
    }
    while end > start {
        let Some(ch) = text[..end].chars().next_back() else {
            break;
        };
        if ch.is_whitespace()
            || ch == '\u{3000}'
            || matches!(
                ch,
                ',' | '，'
                    | ';'
                    | '；'
                    | '。'
                    | '.'
                    | '、'
                    | '!'
                    | '！'
                    | '?'
                    | '？'
                    | ')'
                    | '）'
                    | ']'
                    | '】'
                    | '}'
                    | '》'
            )
        {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    (start, end)
}

fn field_capture<'a>(caps: &'a Captures<'a>) -> Option<(usize, usize)> {
    for index in 1..=4 {
        if let Some(m) = caps.get(index) {
            if m.start() < m.end() {
                return Some((m.start(), m.end()));
            }
        }
    }
    None
}

pub fn redact_text(text: &str, rules: &[Rule], style: MaskStyle) -> Redaction {
    let compiled = compile_rules(rules);
    redact_with_compiled(text, &compiled, style)
}

pub fn redact_with_compiled(text: &str, compiled: &[CompiledRule], style: MaskStyle) -> Redaction {
    apply(text, compiled, style, &mut Plan::default())
}
pub fn apply(
    text: &str,
    compiled: &[CompiledRule],
    style: MaskStyle,
    plan: &mut Plan,
) -> Redaction {
    let mut hits = Vec::new();
    let normalized = std::sync::OnceLock::<(String, Vec<usize>)>::new();
    for compiled_rule in compiled {
        for matcher in &compiled_rule.matchers {
            if matcher.field {
                for caps in matcher.regex.captures_iter(text) {
                    let Some((start, end)) = field_capture(&caps) else {
                        continue;
                    };
                    let (start, end) = trim_field_range(text, start, end);
                    push_hit(
                        &mut hits,
                        start,
                        end,
                        &compiled_rule.rule.id,
                        &matcher.label,
                    );
                }
            } else {
                let numeric = compiled_rule.rule.builtin
                    && matches!(
                        compiled_rule.rule.id.as_str(),
                        "id-card" | "phone" | "bank-card"
                    );
                let normalized = if numeric && text.contains(|c| ('０'..='９').contains(&c)) {
                    Some(normalized.get_or_init(|| {
                        let mut indexes = Vec::new();
                        let mut out = String::new();
                        for (i, c) in text.char_indices() {
                            let c = if ('０'..='９').contains(&c) {
                                char::from_u32(c as u32 - 0xfee0).unwrap()
                            } else {
                                c
                            };
                            indexes.extend(std::iter::repeat_n(i, c.len_utf8()));
                            out.push(c)
                        }
                        indexes.push(text.len());
                        (out, indexes)
                    }))
                } else {
                    None
                };
                for m in matcher
                    .regex
                    .find_iter(normalized.map_or(text, |v| v.0.as_str()))
                {
                    let (start, end) =
                        normalized.map_or((m.start(), m.end()), |v| (v.1[m.start()], v.1[m.end()]));
                    if numeric
                        && (text[..start]
                            .chars()
                            .next_back()
                            .is_some_and(char::is_numeric)
                            || text[end..].chars().next().is_some_and(char::is_numeric))
                    {
                        continue;
                    }
                    push_hit(
                        &mut hits,
                        start,
                        end,
                        &compiled_rule.rule.id,
                        &matcher.label,
                    );
                }
            }
        }
    }

    for value in &plan.choices.manual {
        if !value.is_empty() {
            for (start, _) in text.match_indices(value) {
                push_hit(&mut hits, start, start + value.len(), "manual", "手动")
            }
        }
    }
    hits.sort_by_key(|hit| (hit.start, std::cmp::Reverse(hit.end)));
    let mut merged: Vec<Hit> = Vec::new();
    for hit in hits {
        if let Some(last) = merged.last_mut().filter(|last| hit.start < last.end) {
            last.end = last.end.max(hit.end)
        } else {
            merged.push(hit)
        }
    }
    let mut hits = merged;
    // 校验失败的号码仍然遮盖，避免测试号和录入错误导致泄露。
    let suspect = hits
        .iter()
        .filter(|h| {
            matches!(h.rule_id.as_str(), "id-card" | "bank-card")
                && !checksum(&h.rule_id, &text[h.start..h.end])
        })
        .count();
    if suspect > 0 {
        plan.suspect += suspect;
    }
    for hit in &mut hits {
        hit.replacement = plan.mask(style, &hit.label, &text[hit.start..hit.end]);
        let start = text.ceil_char_boundary(hit.start.saturating_sub(48));
        let end = text.floor_char_boundary((hit.end + 48).min(text.len()));
        plan.findings.last_mut().unwrap().context = format!(
            "{}【{}】{}",
            &text[start..hit.start],
            text[hit.start..hit.end]
                .chars()
                .take(36)
                .collect::<String>(),
            &text[hit.end..end]
        );
    }
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    for hit in &hits {
        if hit.start < cursor {
            continue;
        }
        output.push_str(&text[cursor..hit.start]);
        output.push_str(&hit.replacement);
        cursor = hit.end;
    }
    output.push_str(&text[cursor..]);

    Redaction { text: output, hits }
}

fn push_hit(hits: &mut Vec<Hit>, start: usize, end: usize, rule_id: &str, label: &str) {
    if start >= end {
        return;
    }
    hits.push(Hit {
        replacement: String::new(),
        rule_id: rule_id.to_string(),
        label: label.to_string(),
        start,
        end,
    });
}

pub fn redact_runs(
    runs: &[String],
    compiled: &[CompiledRule],
    style: MaskStyle,
) -> (Vec<String>, Vec<Hit>) {
    apply_runs(runs, compiled, style, &mut Plan::default())
}
pub fn apply_runs(
    runs: &[String],
    compiled: &[CompiledRule],
    style: MaskStyle,
    plan: &mut Plan,
) -> (Vec<String>, Vec<Hit>) {
    if runs.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let text: String = runs.concat();
    let redaction = apply(&text, compiled, style, plan);
    plan.block(&text, &redaction.text);
    let mut result = Vec::with_capacity(runs.len());
    let mut run_start = 0;
    for run in runs {
        let run_end = run_start + run.len();
        let mut output = String::with_capacity(run.len());
        let mut cursor = run_start;
        for hit in &redaction.hits {
            if hit.end <= run_start || hit.start >= run_end {
                continue;
            }
            let start = hit.start.max(run_start);
            let end = hit.end.min(run_end);
            if start > cursor {
                output.push_str(&text[cursor..start]);
            }
            if hit.start >= run_start && hit.start < run_end {
                output.push_str(&hit.replacement);
            }
            cursor = cursor.max(end);
        }
        if cursor < run_end {
            output.push_str(&text[cursor..run_end]);
        }
        result.push(output);
        run_start = run_end;
    }
    (result, redaction.hits)
}

pub fn normalize_header(header: &str) -> String {
    let mut header = header.trim().to_lowercase();
    for marker in ["(", "（", "[", "【", "*", "：", ":"] {
        if let Some(index) = header.find(marker) {
            header.truncate(index);
        }
    }
    header
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '\u{3000}')
        .collect()
}

pub fn match_header(header: &str, rules: &[Rule]) -> Option<(String, String)> {
    let normalized = normalize_header(header);
    if normalized.is_empty() {
        return None;
    }
    for rule in rules.iter().filter(|rule| rule.enabled) {
        if let RuleSpec::Field { fields } = &rule.spec {
            for field in fields {
                if normalize_header(field) == normalized {
                    return Some((rule.id.clone(), field.trim().to_string()));
                }
            }
        }
    }
    None
}

pub fn field_columns(headers: &[String], rules: &[Rule]) -> Vec<Option<(String, String)>> {
    headers
        .iter()
        .map(|header| match_header(header, rules))
        .collect()
}

fn checksum(rule: &str, raw: &str) -> bool {
    let digits: Vec<u32> = raw
        .chars()
        .filter_map(|c| match c {
            '０'..='９' => Some(c as u32 - '０' as u32),
            'X' | 'x' => Some(10),
            _ => c.to_digit(10),
        })
        .collect();
    if rule == "id-card" {
        let weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
        let sum: u32 = digits.iter().zip(weights).map(|(a, b)| a * b).sum();
        digits.len() == 18 && digits[17] == [1, 0, 10, 9, 8, 7, 6, 5, 4, 3, 2][(sum % 11) as usize]
    } else {
        digits
            .iter()
            .rev()
            .enumerate()
            .map(|(i, &d)| {
                if i % 2 == 0 {
                    d
                } else if d >= 5 {
                    2 * d - 9
                } else {
                    2 * d
                }
            })
            .sum::<u32>()
            % 10
            == 0
    }
}
#[test]
fn test_checksum() {
    assert!(checksum("id-card", "11010519491231002X"));
    assert!(checksum("bank-card", "4111 1111 1111 1111"));
    assert!(!checksum("bank-card", "4111 1111 1111 1112"));
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::default_rules;

    #[test]
    fn masks_phone_and_email() {
        let rules = default_rules();
        let result = redact_text(
            "联系 13800138000 或 test.user@example.com，谢谢。",
            &rules,
            MaskStyle::Tag,
        );
        assert!(result.text.contains("[电话]"));
        assert!(result.text.contains("[邮箱]"));
        assert_eq!(result.hits.len(), 2);
    }

    #[test]
    fn masks_id_before_bank_card() {
        let rules = default_rules();
        let result = redact_text("身份证 110105199003071234", &rules, MaskStyle::Tag);
        assert_eq!(result.hits[0].label, "身份证");
    }

    #[test]
    fn masks_labelled_name() {
        let rules = default_rules();
        let result = redact_text("姓名：张三，电话：13800138000", &rules, MaskStyle::Tag);
        assert!(result.text.contains("[姓名]"));
        assert!(result.text.contains("[电话]"));
    }

    #[test]
    fn field_rule_does_not_eat_next_field() {
        let rules = default_rules();
        let result = redact_text("姓名：张三\t电话：13800138000", &rules, MaskStyle::Tag);
        assert!(result.text.contains("[姓名]"));
        assert!(result.text.contains("[电话]"));
    }

    #[test]
    fn header_matches_exact_field() {
        let rules = default_rules();
        assert_eq!(
            match_header("姓名（必填）", &rules).map(|(_, field)| field),
            Some("姓名".to_string())
        );
        assert!(match_header("邮箱地址", &rules).is_none());
    }

    #[test]
    fn runs_split_value_is_removed_everywhere() {
        let rules = default_rules();
        let compiled = compile_rules(&rules);
        let runs = vec![
            "电话：138".to_string(),
            "0013".to_string(),
            "8000".to_string(),
        ];
        let (out, hits) = redact_runs(&runs, &compiled, MaskStyle::Tag);
        assert_eq!(hits.len(), 1);
        assert!(out.concat().contains("[电话]"));
        assert!(!out.concat().contains("13800138000"));
    }
}
