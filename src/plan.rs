use crate::model::{HitCount, MaskStyle, Preview};
use std::collections::{HashMap, HashSet};

// 仅在同一文件队列中共享；清空队列即释放，剪贴板另建独立映射。
#[derive(Clone, Default)]
pub struct Numbers(std::sync::Arc<std::sync::Mutex<HashMap<String, HashMap<String, String>>>>);
#[derive(Clone, Default)]
pub struct Choices {
    pub numbers: Numbers,
    pub manual: HashSet<String>,
    pub once: HashSet<(usize, String)>,
    pub all: HashSet<String>,
}
#[derive(Clone)]
pub struct Finding {
    pub label: String,
    pub value: String,
    pub result: String,
    pub ignored: bool,
    pub context: String,
}
#[derive(Default)]
pub struct Plan {
    pub suspect: usize,
    pub choices: Choices,
    pub findings: Vec<Finding>,
    pub warnings: Vec<String>,

    pub reverse: HashMap<String, String>,
    pub original: String,
    pub result: String,
    pub clipped: bool,
}
impl Plan {
    pub fn mask(&mut self, style: MaskStyle, label: &str, value: &str) -> String {
        let ignored = self.choices.all.contains(value)
            || (!self.choices.once.is_empty()
                && self
                    .choices
                    .once
                    .contains(&(self.findings.len(), value.to_owned())));
        let result = if ignored {
            value.to_owned()
        } else if style == MaskStyle::Number {
            let mut map = self
                .choices
                .numbers
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let values = map.entry(label.to_owned()).or_default();
            let n = values.len() + 1;
            let tag = values
                .entry(value.to_owned())
                .or_insert_with(|| format!("[{label}{n:02}]"));
            self.reverse.insert(tag.clone(), value.to_owned());
            tag.clone()
        } else {
            style.replacement(label)
        };
        self.findings.push(Finding {
            label: label.to_owned(),
            value: value.to_owned(),
            result: result.clone(),
            ignored,
            context: String::new(),
        });
        result
    }
    pub fn block(&mut self, before: &str, after: &str) {
        for (dest, src) in [(&mut self.original, before), (&mut self.result, after)] {
            if dest.len() >= 24000 {
                self.clipped = true;
                continue;
            }
            if !dest.is_empty() {
                dest.push('\n')
            }
            let end = src.floor_char_boundary((24000 - dest.len()).min(src.len()));
            dest.push_str(&src[..end]);
            self.clipped |= end < src.len();
        }
    }
    pub fn preview(&self) -> Preview {
        let mut stats: Vec<HitCount> = vec![];
        let mut hits = 0;
        for f in self.findings.iter().filter(|f| !f.ignored) {
            hits += 1;
            if let Some(s) = stats.iter_mut().find(|s| s.label == f.label) {
                s.count += 1
            } else {
                stats.push(HitCount {
                    label: f.label.clone(),
                    count: 1,
                })
            }
        }
        let mut note = format!("全文规则扫描 · 已忽略 {} 处", self.findings.len() - hits);
        if self.suspect > 0 {
            note.push_str(&format!(" · {} 处号码校验异常，建议复核", self.suspect));
        }
        for warning in &self.warnings {
            note.push_str(" · ");
            note.push_str(warning)
        }
        Preview {
            original: self.original.clone(),
            redacted: self.result.clone(),
            hits,
            stats,
            truncated: self.clipped,
            note: Some(note),
        }
    }
    pub fn restore(&self, text: &str) -> String {
        let tokens = regex::Regex::new(r"\[[^\[\]\r\n]+\]").unwrap();
        tokens
            .replace_all(text, |c: &regex::Captures<'_>| {
                self.reverse
                    .get(&c[0])
                    .cloned()
                    .unwrap_or_else(|| c[0].to_owned())
            })
            .into_owned()
    }
}

#[cfg(test)]
mod regression {
    use super::*;
    use crate::model::default_rules;
    use crate::rules::{apply, compile_rules};
    #[test]
    fn chinese_and_fullwidth() {
        let rules = compile_rules(&default_rules());
        for value in [
            "13800138000",
            "１３８００１３８０００",
            "138-0013-8000",
            "138 0013 8000",
        ] {
            assert_eq!(
                apply(
                    &format!("请拨打{value}联系我"),
                    &rules,
                    MaskStyle::Tag,
                    &mut Plan::default()
                )
                .text,
                "请拨打[电话]联系我"
            );
        }
        assert_eq!(
            apply(
                "证件为11010519491231002X请核对",
                &rules,
                MaskStyle::Tag,
                &mut Plan::default()
            )
            .text,
            "证件为[身份证]请核对"
        );
        assert_eq!(
            apply(
                "密码：abc-13800138000-xyz",
                &rules,
                MaskStyle::Tag,
                &mut Plan::default()
            )
            .text,
            "密码：[密码]"
        );
    }
    #[test]
    fn reversible_numbers_and_review() {
        let mut p = Plan::default();
        let rules = compile_rules(&default_rules());
        let text = "姓名：张三，姓名：李四，姓名：张三";
        let result = apply(text, &rules, MaskStyle::Number, &mut p);
        assert_eq!(
            result.text,
            "姓名：[姓名01]，姓名：[姓名02]，姓名：[姓名01]"
        );
        assert_eq!(p.restore(&result.text), text);
        let mut p = Plan::default();
        p.choices.once.insert((0, "张三".into()));
        assert_eq!(
            apply(text, &rules, MaskStyle::Tag, &mut p).text,
            "姓名：张三，姓名：[姓名]，姓名：[姓名]"
        );
    }
}
#[cfg(test)]
mod more_tests {
    use super::*;
    use crate::{
        model::{Rule, RuleSpec},
        rules::{apply, compile_rules},
    };
    #[test]
    fn batch_ids_and_manual_mask() {
        let mut a = Plan::default();
        let mut b = Plan::default();
        b.choices.numbers = a.choices.numbers.clone();
        assert_eq!(a.mask(MaskStyle::Number, "姓名", "张三"), "[姓名01]");
        assert_eq!(b.mask(MaskStyle::Number, "姓名", "李四"), "[姓名02]");
        assert_eq!(b.mask(MaskStyle::Number, "姓名", "张三"), "[姓名01]");
        b.choices.manual.insert("长安".into());
        assert_eq!(
            apply("项目长安", &[], MaskStyle::Tag, &mut b).text,
            "项目[手动]"
        );
    }
    #[test]
    fn keyword_never_becomes_its_own_tag() {
        let rule = Rule::custom(
            "k".into(),
            "k".into(),
            String::new(),
            "长安".into(),
            RuleSpec::Keyword {
                text: "长安".into(),
            },
        );
        let r = apply(
            "长安",
            &compile_rules(&[rule]),
            MaskStyle::Tag,
            &mut Plan::default(),
        );
        assert_eq!(r.text, "[关键词]");
    }
}
