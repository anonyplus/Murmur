//! Editable, Pack-Structured Spoken Commands Engine.
//!
//! Designed with the exact same modular, transparent pack model as Murmur's Vocabulary Packs:
//! - **4 Built-In Toggleable Command Packs** (`Editing & Undo`, `Punctuation & Symbols`,
//!   `Formatting & Clinical`, `Arabic Commands`) — every individual rule can be toggled off,
//!   extended with custom triggers, or reset to defaults cleanly.
//! - **Custom User Command Packs** — create packs of custom spoken macros, templates, or
//!   editing phrases (e.g. `"insert signature"` -> multi-line text, `"delete last N words"`).
//! - **Smart Contextual Numeric Delete (`"delete the last two words"`):** Dynamically parses
//!   digits (`1..=50`) and number words (`one`..`twenty`, plus Arabic forms) and deletes
//!   *strictly* the N words immediately preceding the spoken command phrase while stripping
//!   the command phrase itself cleanly.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandAction {
    InsertText(String),
    ClosePunct(String),
    CloseKeepFollowing(String),
    OpenPunct(String),
    TightPunct(String),
    NewLine,
    NewParagraph,
    DeleteLastWords(u32),
    DeleteLastClause,
    DeleteLastSentence,
}

impl CommandAction {
    pub fn short_label(&self) -> String {
        match self {
            Self::InsertText(s) => {
                let preview = s.replace('\n', "↵");
                if preview.chars().count() > 26 {
                    let cut: String = preview.chars().take(24).collect();
                    format!("\"{cut}…\"")
                } else {
                    format!("\"{preview}\"")
                }
            }
            Self::ClosePunct(p)
            | Self::CloseKeepFollowing(p)
            | Self::OpenPunct(p)
            | Self::TightPunct(p) => p.clone(),
            Self::NewLine => "↵ New line".into(),
            Self::NewParagraph => "¶ New paragraph".into(),
            Self::DeleteLastWords(1) => "⌫ Last word".into(),
            Self::DeleteLastWords(n) => format!("⌫ Last {n} words"),
            Self::DeleteLastClause => "⌫ Last clause".into(),
            Self::DeleteLastSentence => "⌫ Last sentence".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpokenCommandRule {
    pub trigger: String,
    pub action: CommandAction,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommandPack {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub rules: Vec<SpokenCommandRule>,
}

pub struct BuiltinCommandPackSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const BUILTIN_COMMAND_PACKS: &[BuiltinCommandPackSpec] = &[
    BuiltinCommandPackSpec {
        id: "editing",
        name: "Editing & Undo",
        description: "Delete last N words (\"delete the last two words\"), undo clauses (\"scratch that\"), and delete sentences.",
    },
    BuiltinCommandPackSpec {
        id: "punctuation",
        name: "Punctuation & Symbols",
        description: "Spoken commas, periods, question/exclamation marks, quotes, parentheses, colons, dashes, and symbols.",
    },
    BuiltinCommandPackSpec {
        id: "formatting",
        name: "Formatting & Clinical",
        description: "New lines, new paragraphs, bullet lists, blood-pressure ratios (120 over 80 → 120/80), and decimals (37 point 5 → 37.5).",
    },
    BuiltinCommandPackSpec {
        id: "arabic",
        name: "Arabic Commands",
        description: "Arabic punctuation, line/paragraph breaks, and word deletion (فاصلة، نقطة، سطر جديد، احذف آخر كلمتين).",
    },
];

pub fn builtin_command_pack_rules(id: &str) -> Vec<SpokenCommandRule> {
    let r = |trigger: &str, action: CommandAction| SpokenCommandRule {
        trigger: trigger.to_string(),
        action,
        enabled: true,
    };
    match id {
        "editing" => vec![
            r("scratch that", CommandAction::DeleteLastClause),
            r("undo that", CommandAction::DeleteLastClause),
            r("delete last word", CommandAction::DeleteLastWords(1)),
            r("delete that word", CommandAction::DeleteLastWords(1)),
            r("delete last sentence", CommandAction::DeleteLastSentence),
            r("delete that sentence", CommandAction::DeleteLastSentence),
        ],
        "punctuation" => vec![
            r("comma", CommandAction::ClosePunct(",".into())),
            r("period", CommandAction::ClosePunct(".".into())),
            r("full stop", CommandAction::ClosePunct(".".into())),
            r("stop", CommandAction::ClosePunct(".".into())),
            r("question mark", CommandAction::ClosePunct("?".into())),
            r("exclamation mark", CommandAction::ClosePunct("!".into())),
            r("exclamation point", CommandAction::ClosePunct("!".into())),
            r("colon", CommandAction::ClosePunct(":".into())),
            r("semicolon", CommandAction::ClosePunct(";".into())),
            r("open parenthesis", CommandAction::OpenPunct("(".into())),
            r("left parenthesis", CommandAction::OpenPunct("(".into())),
            r("open bracket", CommandAction::OpenPunct("[".into())),
            r("close parenthesis", CommandAction::CloseKeepFollowing(")".into())),
            r("right parenthesis", CommandAction::CloseKeepFollowing(")".into())),
            r("close bracket", CommandAction::CloseKeepFollowing("]".into())),
            r("open quote", CommandAction::OpenPunct("\"".into())),
            r("open quotation", CommandAction::OpenPunct("\"".into())),
            r("close quote", CommandAction::CloseKeepFollowing("\"".into())),
            r("close quotation", CommandAction::CloseKeepFollowing("\"".into())),
            r("hyphen", CommandAction::TightPunct("-".into())),
            r("dash", CommandAction::TightPunct("-".into())),
            r("slash", CommandAction::TightPunct("/".into())),
            r("forward slash", CommandAction::TightPunct("/".into())),
            r("percent sign", CommandAction::CloseKeepFollowing("%".into())),
            r("at sign", CommandAction::TightPunct("@".into())),
            r("hashtag", CommandAction::OpenPunct("#".into())),
        ],
        "formatting" => vec![
            r("new line", CommandAction::NewLine),
            r("next line", CommandAction::NewLine),
            r("new paragraph", CommandAction::NewParagraph),
            r("next paragraph", CommandAction::NewParagraph),
            r("bullet point", CommandAction::InsertText("\n- ".into())),
            r("next bullet", CommandAction::InsertText("\n- ".into())),
        ],
        "arabic" => vec![
            r("فاصلة", CommandAction::ClosePunct("،".into())),
            r("فاصلة منقوطة", CommandAction::ClosePunct(";".into())),
            r("نقطة", CommandAction::ClosePunct(".".into())),
            r("علامة استفهام", CommandAction::ClosePunct("؟".into())),
            r("علامة تعجب", CommandAction::ClosePunct("!".into())),
            r("نقطتان", CommandAction::ClosePunct(":".into())),
            r("نقطتين", CommandAction::ClosePunct(":".into())),
            r("سطر جديد", CommandAction::NewLine),
            r("فقرة جديدة", CommandAction::NewParagraph),
            r("احذف آخر كلمة", CommandAction::DeleteLastWords(1)),
            r("امسح آخر كلمة", CommandAction::DeleteLastWords(1)),
            r("احذف آخر كلمتين", CommandAction::DeleteLastWords(2)),
            r("امسح آخر كلمتين", CommandAction::DeleteLastWords(2)),
        ],
        _ => Vec::new(),
    }
}

fn default_true() -> bool {
    true
}

fn default_enabled_command_packs() -> Vec<String> {
    BUILTIN_COMMAND_PACKS
        .iter()
        .map(|p| p.id.to_string())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpokenCommandsConfig {
    /// Active built-in command pack IDs (`"editing"`, `"punctuation"`, `"formatting"`, `"arabic"`).
    #[serde(default = "default_enabled_command_packs")]
    pub enabled_builtin_packs: Vec<String>,
    /// Normalized triggers disabled by the user inside specific built-in packs.
    #[serde(default)]
    pub disabled_builtin_triggers: HashMap<String, Vec<String>>,
    /// Extra user rules added directly inside built-in packs.
    #[serde(default)]
    pub added_builtin_rules: HashMap<String, Vec<SpokenCommandRule>>,
    /// Dynamic natural-language word deletion (`"delete [the] last <N> words"`, 1..=50).
    #[serde(default = "default_true")]
    pub dynamic_delete_words: bool,
    /// Clinical numeric patterns (`"120 over 80" → "120/80"`, `"37 point 5" → "37.5"`).
    #[serde(default = "default_true")]
    pub clinical_numbers: bool,
    /// User-created custom command packs (macros, signatures, snippets, custom edits).
    #[serde(default)]
    pub custom_packs: Vec<CustomCommandPack>,
}

impl Default for SpokenCommandsConfig {
    fn default() -> Self {
        Self {
            enabled_builtin_packs: default_enabled_command_packs(),
            disabled_builtin_triggers: HashMap::new(),
            added_builtin_rules: HashMap::new(),
            dynamic_delete_words: true,
            clinical_numbers: true,
            custom_packs: Vec::new(),
        }
    }
}

impl SpokenCommandsConfig {
    pub fn is_builtin_enabled(&self, id: &str) -> bool {
        self.enabled_builtin_packs.iter().any(|x| x == id)
    }

    pub fn set_builtin_enabled(&mut self, id: &str, on: bool) {
        if on {
            if !self.is_builtin_enabled(id) {
                self.enabled_builtin_packs.push(id.to_string());
            }
        } else {
            self.enabled_builtin_packs.retain(|x| x != id);
        }
    }

    pub fn effective_builtin_rules(&self, id: &str) -> Vec<SpokenCommandRule> {
        let disabled: HashSet<String> = self
            .disabled_builtin_triggers
            .get(id)
            .map(|v| v.iter().map(|s| normalize_trigger(s)).collect())
            .unwrap_or_default();

        let mut out = Vec::new();
        let mut seen = HashSet::new();

        if let Some(added) = self.added_builtin_rules.get(id) {
            for rule in added {
                let key = normalize_trigger(&rule.trigger);
                if !key.is_empty() && seen.insert(key) {
                    out.push(rule.clone());
                }
            }
        }
        for mut rule in builtin_command_pack_rules(id) {
            let key = normalize_trigger(&rule.trigger);
            if seen.insert(key.clone()) {
                if disabled.contains(&key) {
                    rule.enabled = false;
                }
                out.push(rule);
            }
        }
        out
    }

    pub fn builtin_has_customizations(&self, id: &str) -> bool {
        self.disabled_builtin_triggers
            .get(id)
            .is_some_and(|v| !v.is_empty())
            || self
                .added_builtin_rules
                .get(id)
                .is_some_and(|v| !v.is_empty())
    }

    pub fn toggle_builtin_rule(&mut self, pack_id: &str, trigger: &str, enabled: bool) {
        let key = normalize_trigger(trigger);
        if key.is_empty() {
            return;
        }
        if let Some(added) = self.added_builtin_rules.get_mut(pack_id)
            && let Some(rule) = added.iter_mut().find(|r| normalize_trigger(&r.trigger) == key)
        {
            rule.enabled = enabled;
            return;
        }
        let dis = self
            .disabled_builtin_triggers
            .entry(pack_id.to_string())
            .or_default();
        if enabled {
            dis.retain(|s| normalize_trigger(s) != key);
        } else if !dis.iter().any(|s| normalize_trigger(s) == key) {
            dis.push(key);
        }
    }

    pub fn add_builtin_rule(&mut self, pack_id: &str, trigger: &str, action: CommandAction) -> bool {
        let trig = trigger.trim();
        let key = normalize_trigger(trig);
        if key.is_empty() {
            return false;
        }
        let list = self
            .added_builtin_rules
            .entry(pack_id.to_string())
            .or_default();
        list.retain(|r| normalize_trigger(&r.trigger) != key);
        list.insert(
            0,
            SpokenCommandRule {
                trigger: trig.to_string(),
                action,
                enabled: true,
            },
        );
        if let Some(dis) = self.disabled_builtin_triggers.get_mut(pack_id) {
            dis.retain(|s| normalize_trigger(s) != key);
        }
        true
    }

    pub fn remove_builtin_rule(&mut self, pack_id: &str, trigger: &str) -> bool {
        let key = normalize_trigger(trigger);
        if key.is_empty() {
            return false;
        }
        if let Some(added) = self.added_builtin_rules.get_mut(pack_id) {
            let before = added.len();
            added.retain(|r| normalize_trigger(&r.trigger) != key);
            if added.len() != before {
                return true;
            }
        }
        self.toggle_builtin_rule(pack_id, trigger, false);
        true
    }

    pub fn reset_builtin_pack(&mut self, pack_id: &str) {
        self.disabled_builtin_triggers.remove(pack_id);
        self.added_builtin_rules.remove(pack_id);
    }

    pub fn active_rule_count(&self) -> usize {
        let mut count = 0usize;
        for spec in BUILTIN_COMMAND_PACKS {
            if self.is_builtin_enabled(spec.id) {
                count += self
                    .effective_builtin_rules(spec.id)
                    .iter()
                    .filter(|r| r.enabled)
                    .count();
            }
        }
        for pack in &self.custom_packs {
            if pack.enabled {
                count += pack.rules.iter().filter(|r| r.enabled).count();
            }
        }
        count
    }

    fn compiled_rule_map(&self) -> (HashMap<String, CommandAction>, usize) {
        let mut map: HashMap<String, CommandAction> = HashMap::new();
        let mut max_words = 1usize;

        // Built-in packs first (custom packs override built-in triggers cleanly!)
        for spec in BUILTIN_COMMAND_PACKS {
            if !self.is_builtin_enabled(spec.id) {
                continue;
            }
            for rule in self.effective_builtin_rules(spec.id) {
                if !rule.enabled {
                    continue;
                }
                let key = normalize_trigger(&rule.trigger);
                if !key.is_empty() {
                    max_words = max_words.max(key.split_whitespace().count());
                    map.insert(key, rule.action);
                }
            }
        }
        for pack in &self.custom_packs {
            if !pack.enabled {
                continue;
            }
            for rule in &pack.rules {
                if !rule.enabled {
                    continue;
                }
                let key = normalize_trigger(&rule.trigger);
                if !key.is_empty() {
                    max_words = max_words.max(key.split_whitespace().count());
                    map.insert(key, rule.action.clone());
                }
            }
        }

        (map, max_words.min(8))
    }
}

// ---------- Tokenizer & Execution Engine ----------

const STOP_PREV_BLOCK: &[&str] = &[
    "to", "not", "don't", "dont", "do", "won't", "wont", "will", "can't", "cant", "cannot",
    "couldn't", "couldnt", "should", "shouldn't", "shouldnt", "must", "please", "never",
    "let's", "lets", "we", "they", "i", "you", "he", "she", "it", "a", "the", "this", "that",
    "bus", "pit", "non", "one", "full", "next", "last", "first", "emergency", "hard", "short",
];

const STOP_NEXT_BLOCK: &[&str] = &[
    "taking", "using", "the", "this", "that", "it", "him", "her", "them", "by", "at", "in",
    "on", "for", "from", "all", "working", "breathing", "bleeding",
];

const DELETE_PREV_BLOCK: &[&str] = &[
    "not", "don't", "dont", "didn't", "didnt", "never", "to", "can't", "cant", "cannot",
    "shouldn't", "shouldnt", "won't", "wont", "wouldn't", "wouldnt",
];

const COLON_PREV_BLOCK: &[&str] = &[
    "the", "a", "his", "her", "their", "my", "your", "ascending", "descending", "transverse",
    "sigmoid", "proximal", "distal", "left", "right", "entire",
];
const COLON_NEXT_BLOCK: &[&str] = &[
    "cancer", "carcinoma", "polyp", "polyps", "tumor", "mass", "biopsy", "resection",
    "surgery", "screening", "prep", "inflammation", "wall", "lumen", "mucosa", "is", "was",
];

const PERIOD_PREV_BLOCK: &[&str] = &[
    "a", "the", "this", "that", "grace", "time", "waiting", "trial", "probation", "recovery",
    "cooling", "billing", "pay", "study", "short", "long", "brief", "menstrual", "incubation",
    "latency", "follow-up", "observation", "retention", "notice", "warm-up", "post-op",
];
const PERIOD_NEXT_BLOCK: &[&str] = &["of", "is", "was", "for", "in", "between", "after", "before"];

const DASH_PREV_BLOCK: &[&str] = &[
    "a", "the", "quick", "mad", "short", "to", "don't", "dont", "do", "will", "can", "please",
    "meter", "yard",
];
const DASH_NEXT_BLOCK: &[&str] = &["of", "to", "out", "off", "into", "away", "board", "cam"];

const SLASH_PREV_BLOCK: &[&str] = &["a", "the", "to", "will", "can", "don't", "dont", "would"];
const SLASH_NEXT_BLOCK: &[&str] = &["costs", "prices", "rates", "the", "a", "it", "their", "our"];

fn normalize_cmd_word(raw: &str) -> String {
    raw.to_lowercase()
        .replace('\u{2019}', "'")
        .chars()
        .map(|c| match c {
            // Unify Arabic Alef variants so "اخر" matches "آخر" cleanly across ASR models
            'أ' | 'إ' | 'آ' => 'ا',
            _ => c,
        })
        .collect()
}

struct CmdTok<'a> {
    raw: &'a str,
    lower: String,
    start: usize,
    end: usize,
}

fn is_cmd_core_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '+' || c == '#'
}

fn split_cmd_tokens(text: &str) -> Vec<CmdTok<'_>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut start_byte: Option<usize> = None;
    let mut end_byte = 0usize;

    for (idx, &(byte_pos, ch)) in chars.iter().enumerate() {
        let is_internal_joiner = matches!(ch, '\'' | '\u{2019}' | '-')
            && start_byte.is_some()
            && chars
                .get(idx + 1)
                .is_some_and(|&(_, next_ch)| next_ch.is_alphanumeric());

        if is_cmd_core_char(ch) || is_internal_joiner {
            if start_byte.is_none() {
                start_byte = Some(byte_pos);
            }
            end_byte = byte_pos + ch.len_utf8();
        } else if let Some(s) = start_byte.take() {
            let raw = &text[s..end_byte];
            if !raw.is_empty() {
                out.push(CmdTok {
                    raw,
                    lower: normalize_cmd_word(raw),
                    start: s,
                    end: end_byte,
                });
            }
        }
    }
    if let Some(s) = start_byte {
        let raw = &text[s..end_byte];
        if !raw.is_empty() {
            out.push(CmdTok {
                raw,
                lower: normalize_cmd_word(raw),
                start: s,
                end: end_byte,
            });
        }
    }
    out
}

pub fn normalize_trigger(s: &str) -> String {
    split_cmd_tokens(s)
        .into_iter()
        .map(|t| t.lower)
        .collect::<Vec<_>>()
        .join(" ")
}

fn cmd_tokens_adjacent(text: &str, slice: &[CmdTok<'_>]) -> bool {
    for w in slice.windows(2) {
        let gap = &text[w[0].end..w[1].start];
        if gap.is_empty() || !gap.chars().all(|c| c == ' ' || c == '\t') {
            return false;
        }
    }
    true
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_spoken_count(word: &str) -> Option<u32> {
    // Support both ASCII digits ("3") and Eastern Arabic numerals ("٣").
    let ascii_digits: String = word
        .chars()
        .map(|c| match c {
            '٠' => '0',
            '١' => '1',
            '٢' => '2',
            '٣' => '3',
            '٤' => '4',
            '٥' => '5',
            '٦' => '6',
            '٧' => '7',
            '٨' => '8',
            '٩' => '9',
            other => other,
        })
        .collect();
    if let Ok(n) = ascii_digits.parse::<u32>()
        && (1..=50).contains(&n)
    {
        return Some(n);
    }
    match word {
        "a" | "one" | "single" | "واحدة" | "واحد" => Some(1),
        "two" | "couple" | "اثنتين" | "اثنين" => Some(2),
        "three" | "ثلاث" | "ثلاثة" => Some(3),
        "four" | "اربع" | "اربعة" => Some(4),
        "five" | "خمس" | "خمسة" => Some(5),
        "six" | "ست" | "ستة" => Some(6),
        "seven" | "سبع" | "سبعة" => Some(7),
        "eight" | "ثمان" | "ثماني" | "ثمانية" => Some(8),
        "nine" | "تسع" | "تسعة" => Some(9),
        "ten" | "عشر" | "عشرة" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        "thirteen" => Some(13),
        "fourteen" => Some(14),
        "fifteen" => Some(15),
        "sixteen" => Some(16),
        "seventeen" => Some(17),
        "eighteen" => Some(18),
        "nineteen" => Some(19),
        "twenty" => Some(20),
        _ => None,
    }
}

/// Match natural spoken word-deletion commands such as:
/// - `"delete the last two words"` / `"delete last 3 words"` / `"remove previous five words"`
/// - `"scratch the last 2 words"` / `"undo last word"`
/// - Arabic: `"احذف آخر 3 كلمات"` / `"امسح آخر أربع كلمات"`
///
/// Returns `(tokens_consumed, words_to_delete)`.
fn match_dynamic_delete_words(
    text: &str,
    tokens: &[CmdTok<'_>],
    i: usize,
    allow_single_word: bool,
    allow_arabic: bool,
) -> Option<(usize, u32)> {
    let verb = tokens[i].lower.as_str();
    let is_en_verb = matches!(verb, "delete" | "remove" | "erase" | "scratch" | "undo");
    let is_ar_verb = allow_arabic && matches!(verb, "احذف" | "امسح");

    if is_en_verb {
        // Guard against conversational negation/infinitive: "don't delete the last two words"
        if i > 0
            && cmd_tokens_adjacent(text, &tokens[i - 1..=i])
            && DELETE_PREV_BLOCK.contains(&tokens[i - 1].lower.as_str())
        {
            return None;
        }
        // Optional "the"
        let mut cur = i + 1;
        if cur < tokens.len()
            && cmd_tokens_adjacent(text, &tokens[i..=cur])
            && tokens[cur].lower == "the"
        {
            cur += 1;
        }
        // Require "last" or "previous"
        if cur >= tokens.len()
            || !cmd_tokens_adjacent(text, &tokens[i..=cur])
            || !matches!(tokens[cur].lower.as_str(), "last" | "previous")
        {
            return None;
        }
        let after_last = cur + 1;
        if after_last >= tokens.len() || !cmd_tokens_adjacent(text, &tokens[i..=after_last]) {
            return None;
        }

        // Pattern A: `delete [the] last word` (count = 1) — honors disabled "delete last word" rule!
        if allow_single_word && tokens[after_last].lower == "word" {
            return Some((after_last - i + 1, 1));
        }

        // Pattern B: `delete [the] last <N> word(s)`
        if let Some(n) = parse_spoken_count(&tokens[after_last].lower) {
            let noun_idx = after_last + 1;
            if noun_idx < tokens.len()
                && cmd_tokens_adjacent(text, &tokens[i..=noun_idx])
                && matches!(tokens[noun_idx].lower.as_str(), "word" | "words")
            {
                return Some((noun_idx - i + 1, n));
            }
        }
    } else if is_ar_verb
        && i + 3 < tokens.len()
        && cmd_tokens_adjacent(text, &tokens[i..=i + 3])
        && tokens[i + 1].lower == "اخر"
        && let Some(n) = parse_spoken_count(&tokens[i + 2].lower)
        && matches!(tokens[i + 3].lower.as_str(), "كلمات" | "كلمة")
    {
        return Some((4, n));
    }

    None
}

fn should_convert_single_punct(
    phrase: &str,
    text: &str,
    tokens: &[CmdTok<'_>],
    i: usize,
    out: &str,
) -> bool {
    let (prev_blk, next_blk): (&[&str], &[&str]) = match phrase {
        "stop" => {
            if out.trim().is_empty() {
                return false;
            }
            (STOP_PREV_BLOCK, STOP_NEXT_BLOCK)
        }
        "colon" => (COLON_PREV_BLOCK, COLON_NEXT_BLOCK),
        "period" => (PERIOD_PREV_BLOCK, PERIOD_NEXT_BLOCK),
        "dash" => (DASH_PREV_BLOCK, DASH_NEXT_BLOCK),
        "slash" => (SLASH_PREV_BLOCK, SLASH_NEXT_BLOCK),
        _ => return true,
    };
    if i > 0
        && cmd_tokens_adjacent(text, &tokens[i - 1..=i])
        && prev_blk.contains(&tokens[i - 1].lower.as_str())
    {
        return false;
    }
    if i + 1 < tokens.len()
        && cmd_tokens_adjacent(text, &tokens[i..=i + 1])
        && next_blk.contains(&tokens[i + 1].lower.as_str())
    {
        return false;
    }
    true
}

fn trim_trailing_horiz_spaces(s: &mut String) {
    while s.ends_with([' ', '\t']) {
        s.pop();
    }
}

fn strip_leading_stray_punct(gap: &str) -> &str {
    gap.trim_start_matches(['.', ',', '،', ';', ':', '؛', '?', '!', '؟'])
}

/// Delete strictly the last `count` words from `out` (the text immediately preceding a spoken
/// `"delete the last N words"` command), preserving any earlier text and cleanly stripping
/// stray punctuation/spaces attached to the deleted words.
fn delete_last_n_words(out: &mut String, count: u32) {
    if count == 0 || out.trim().is_empty() {
        return;
    }
    let mut remaining = count;
    while remaining > 0 {
        trim_trailing_horiz_spaces(out);
        if out.is_empty() {
            break;
        }
        // Strip trailing punctuation/standalone dashes attached before the deleted word
        while out.ends_with([',', '،', ';', ':', '؛', '.', '?', '!', '؟', '"', '\'', ')', '-', '—'])
        {
            out.pop();
            trim_trailing_horiz_spaces(out);
        }
        if out.is_empty() {
            break;
        }
        let mut word_start = out.len();
        let mut saw_word_char = false;
        for (idx, ch) in out.char_indices().rev() {
            if ch.is_whitespace() {
                if saw_word_char {
                    break;
                }
            } else {
                saw_word_char = true;
                word_start = idx;
            }
        }
        if !saw_word_char {
            out.clear();
            break;
        }
        let removed = &out[word_start..];
        let is_real_word = removed.chars().any(char::is_alphanumeric);
        out.truncate(word_start);
        trim_trailing_horiz_spaces(out);
        if is_real_word {
            remaining -= 1;
        }
    }
}

fn ends_with_abbreviation(prefix: &str) -> bool {
    let word = prefix
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '(' | '"' | '\''))
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        word.as_str(),
        "dr" | "mr" | "mrs" | "ms" | "prof" | "st" | "vs" | "etc" | "e.g" | "i.e" | "inc" | "jr" | "sr"
    )
}

fn delete_preceding_sentence(out: &mut String) {
    trim_trailing_horiz_spaces(out);
    if out.ends_with(['.', '?', '!', '؟']) && !out.ends_with("...") {
        out.pop();
        trim_trailing_horiz_spaces(out);
    }
    let bytes = out.as_bytes();
    let mut last_end: Option<usize> = None;
    for (idx, ch) in out.char_indices() {
        if !matches!(ch, '.' | '?' | '!' | '؟' | '\n') {
            continue;
        }
        if ch == '.' {
            let prev_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
            let next_idx = idx + 1;
            let next_digit = next_idx < bytes.len() && bytes[next_idx].is_ascii_digit();
            if (prev_digit && next_digit) || ends_with_abbreviation(&out[..idx]) {
                continue;
            }
        }
        last_end = Some(idx + ch.len_utf8());
    }
    if let Some(end_idx) = last_end {
        out.truncate(end_idx);
    } else {
        out.clear();
    }
}

fn delete_preceding_clause(out: &mut String) {
    trim_trailing_horiz_spaces(out);
    if out.ends_with(['.', ',', '،', ':', ';', '؛', '?', '!', '؟']) && !out.ends_with("...") {
        out.pop();
        trim_trailing_horiz_spaces(out);
    }

    let bytes = out.as_bytes();
    let mut last_delim_end: Option<usize> = None;
    for (idx, ch) in out.char_indices() {
        if !matches!(
            ch,
            '.' | '?' | '!' | ',' | ':' | ';' | '\n' | '،' | '؟' | '؛'
        ) {
            continue;
        }
        if matches!(ch, '.' | ':') {
            let prev_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
            let next_idx = idx + ch.len_utf8();
            let next_digit = next_idx < bytes.len() && bytes[next_idx].is_ascii_digit();
            if prev_digit && next_digit {
                continue;
            }
        }
        last_delim_end = Some(idx + ch.len_utf8());
    }

    if let Some(end_idx) = last_delim_end {
        out.truncate(end_idx);
        return;
    }

    let mut word_starts: Vec<usize> = Vec::new();
    let mut in_word = false;
    for (idx, ch) in out.char_indices() {
        if ch.is_whitespace() {
            in_word = false;
        } else if !in_word {
            in_word = true;
            word_starts.push(idx);
        }
    }
    if word_starts.len() <= 6 {
        out.clear();
    } else {
        let cut = word_starts[word_starts.len() - 6];
        out.truncate(cut);
        trim_trailing_horiz_spaces(out);
    }
}

fn capitalize_first_ascii_word(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let rest = chars.as_str();
    let next_is_upper = rest.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if first.is_ascii_lowercase() && !next_is_upper {
        let mut s = String::with_capacity(word.len());
        s.push(first.to_ascii_uppercase());
        s.push_str(rest);
        s
    } else {
        word.to_string()
    }
}

pub(crate) fn dedup_punctuation(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '.' {
            let start = i;
            while i < chars.len() && chars[i] == '.' {
                i += 1;
            }
            let count = i - start;
            if count >= 3 {
                out.push_str("...");
            } else {
                if out.ends_with([',', '،']) {
                    out.pop();
                }
                if !out.ends_with(['?', '!', '؟']) {
                    out.push('.');
                }
            }
            continue;
        }
        if matches!(ch, ',' | '،' | '?' | '؟' | '!' | ':' | ';' | '؛') {
            while i + 1 < chars.len() && chars[i + 1] == ch {
                i += 1;
            }
            if matches!(ch, '?' | '؟' | '!')
                && out.ends_with([',', '،', '.'])
                && !out.ends_with("...")
            {
                out.pop();
            }
            out.push(ch);
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn auto_capitalize_sentences(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut after_term_punct = false;
    let mut cap_next = false;

    for (idx, &ch) in chars.iter().enumerate() {
        match ch {
            '.' | '?' | '!' => {
                out.push(ch);
                after_term_punct = true;
                cap_next = false;
            }
            '\n' => {
                out.push(ch);
                after_term_punct = false;
                cap_next = true;
            }
            ' ' | '\t' => {
                out.push(ch);
                if after_term_punct {
                    cap_next = true;
                    after_term_punct = false;
                }
            }
            '(' | '"' | '\'' => {
                out.push(ch);
                after_term_punct = false;
            }
            c if c.is_ascii_lowercase() => {
                let next_is_upper = chars
                    .get(idx + 1)
                    .is_some_and(|n| n.is_ascii_uppercase());
                if cap_next && !next_is_upper {
                    out.push(c.to_ascii_uppercase());
                } else {
                    out.push(c);
                }
                cap_next = false;
                after_term_punct = false;
            }
            _ => {
                out.push(ch);
                cap_next = false;
                after_term_punct = false;
            }
        }
    }
    out
}

fn clean_line_punct_spaces(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == ' ' {
            let next = chars.get(i + 1).copied();
            let drop_before = matches!(
                next,
                Some(',' | '.' | '?' | '!' | ':' | ';' | ')' | '،' | '؟')
            );
            let drop_after = out.ends_with('(');
            if !drop_before && !drop_after {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

pub fn collapse_spaces(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let joined = normalized
        .split('\n')
        .map(|raw_line| {
            let mut line = String::with_capacity(raw_line.len());
            let mut prev_space = false;
            for ch in raw_line.chars() {
                if ch == ' ' || ch == '\t' {
                    if !prev_space {
                        line.push(' ');
                        prev_space = true;
                    }
                } else {
                    prev_space = false;
                    line.push(ch);
                }
            }
            clean_line_punct_spaces(line.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut out = String::with_capacity(joined.len());
    let mut nl_run = 0usize;
    for ch in joined.chars() {
        if ch == '\n' {
            nl_run += 1;
            if nl_run <= 2 {
                out.push('\n');
            }
        } else {
            nl_run = 0;
            out.push(ch);
        }
    }
    out
}

/// Apply all enabled spoken command packs, custom rules, dynamic `"delete last N words"`,
/// and clinical numeric formatting to `text`.
pub fn apply_spoken_commands_with_config(text: &str, cfg: &SpokenCommandsConfig) -> String {
    let tokens = split_cmd_tokens(text);
    if tokens.is_empty() {
        return collapse_spaces(text);
    }

    let (rule_map, max_rule_words) = cfg.compiled_rule_map();
    let editing_on = cfg.is_builtin_enabled("editing");
    let formatting_on = cfg.is_builtin_enabled("formatting");
    let arabic_on = cfg.is_builtin_enabled("arabic");
    let delete_last_word_disabled = cfg
        .disabled_builtin_triggers
        .get("editing")
        .is_some_and(|v| v.iter().any(|s| normalize_trigger(s) == "delete last word"));

    let orig_starts_ascii_upper = text
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| c.is_ascii_uppercase());

    let mut out = String::with_capacity(text.len() + 16);
    let mut cursor_byte = 0usize;
    let mut i = 0usize;
    let mut suppress_next_space = false;
    let mut swallow_gap_punct = false;
    let mut capitalize_next_word = false;
    let mut last_was_delete = false;

    while i < tokens.len() {
        let tok = &tokens[i];
        if tok.start > cursor_byte {
            let mut gap = &text[cursor_byte..tok.start];
            if swallow_gap_punct {
                gap = strip_leading_stray_punct(gap);
            }
            if suppress_next_space {
                gap = gap.trim_start_matches([' ', '\t']);
            }
            out.push_str(gap);
        }
        suppress_next_space = false;
        swallow_gap_punct = false;

        // 1. Clinical numeric patterns (`<digits> over <digits>`, `<digits> point <digits>`)
        if formatting_on
            && cfg.clinical_numbers
            && i + 2 < tokens.len()
            && cmd_tokens_adjacent(text, &tokens[i..i + 3])
        {
            let a = tokens[i].raw;
            let mid = tokens[i + 1].lower.as_str();
            let b = tokens[i + 2].raw;
            if is_ascii_digits(a) && is_ascii_digits(b) {
                if mid == "over" {
                    out.push_str(a);
                    out.push('/');
                    out.push_str(b);
                    cursor_byte = tokens[i + 2].end;
                    i += 3;
                    capitalize_next_word = false;
                    last_was_delete = false;
                    continue;
                } else if mid == "point" {
                    out.push_str(a);
                    out.push('.');
                    out.push_str(b);
                    cursor_byte = tokens[i + 2].end;
                    i += 3;
                    capitalize_next_word = false;
                    last_was_delete = false;
                    continue;
                }
            }
        }

        // 2. Dynamic natural word-deletion (`"delete [the] last <N> words"`)
        let dynamic_del = if editing_on && cfg.dynamic_delete_words {
            match_dynamic_delete_words(text, &tokens, i, !delete_last_word_disabled, arabic_on)
        } else {
            None
        };

        // 3. Longest-first lookup across all active built-in & custom command rules
        let mut rule_hit: Option<(usize, CommandAction)> = None;
        let max_span = max_rule_words.min(tokens.len() - i);
        for span in (1..=max_span).rev() {
            if span > 1 && !cmd_tokens_adjacent(text, &tokens[i..i + span]) {
                continue;
            }
            let phrase = if span == 1 {
                tokens[i].lower.clone()
            } else {
                tokens[i..i + span]
                    .iter()
                    .map(|t| t.lower.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if let Some(action) = rule_map.get(&phrase) {
                // Contextual guards for overloaded English single-word punctuation triggers
                if span == 1
                    && matches!(
                        action,
                        CommandAction::ClosePunct(_) | CommandAction::TightPunct(_)
                    )
                    && !should_convert_single_punct(&phrase, text, &tokens, i, &out)
                {
                    continue;
                }
                rule_hit = Some((span, action.clone()));
                break;
            }
        }

        // Prefer static/custom rules on equal span; let dynamic delete win only when strictly longer!
        let chosen = match (dynamic_del, rule_hit) {
            (Some((d_span, n)), Some((r_span, _))) if d_span > r_span => {
                Some((d_span, CommandAction::DeleteLastWords(n)))
            }
            (Some((d_span, n)), None) => Some((d_span, CommandAction::DeleteLastWords(n))),
            (_, r) => r,
        };

        if let Some((span, action)) = chosen {
            match action {
                CommandAction::InsertText(ref ins) => {
                    if ins.starts_with('\n') {
                        trim_trailing_horiz_spaces(&mut out);
                    }
                    out.push_str(ins);
                    suppress_next_space = ins.ends_with([' ', '\n']);
                    swallow_gap_punct = ins.starts_with('\n');
                    last_was_delete = false;
                }
                CommandAction::NewParagraph => {
                    trim_trailing_horiz_spaces(&mut out);
                    if out.ends_with("\n\n") {
                    } else if out.ends_with('\n') {
                        out.push('\n');
                    } else {
                        out.push_str("\n\n");
                    }
                    suppress_next_space = true;
                    swallow_gap_punct = true;
                    last_was_delete = false;
                }
                CommandAction::NewLine => {
                    trim_trailing_horiz_spaces(&mut out);
                    out.push('\n');
                    suppress_next_space = true;
                    swallow_gap_punct = true;
                    last_was_delete = false;
                }
                CommandAction::ClosePunct(ref p) => {
                    trim_trailing_horiz_spaces(&mut out);
                    if out.ends_with(['.', ',', '،', '?', '؟', '!', ':', ';', '؛'])
                        && !out.ends_with("...")
                    {
                        out.pop();
                        trim_trailing_horiz_spaces(&mut out);
                    }
                    out.push_str(p);
                    suppress_next_space = false;
                    swallow_gap_punct = true;
                    last_was_delete = false;
                }
                CommandAction::CloseKeepFollowing(ref p) => {
                    trim_trailing_horiz_spaces(&mut out);
                    out.push_str(p);
                    suppress_next_space = false;
                    swallow_gap_punct = false;
                    last_was_delete = false;
                }
                CommandAction::OpenPunct(ref p) => {
                    out.push_str(p);
                    suppress_next_space = true;
                    swallow_gap_punct = true;
                    last_was_delete = false;
                }
                CommandAction::TightPunct(ref p) => {
                    trim_trailing_horiz_spaces(&mut out);
                    out.push_str(p);
                    suppress_next_space = true;
                    swallow_gap_punct = true;
                    last_was_delete = false;
                }
                CommandAction::DeleteLastWords(n) => {
                    delete_last_n_words(&mut out, n);
                    swallow_gap_punct = true;
                    last_was_delete = true;
                    if out.is_empty() {
                        suppress_next_space = true;
                        capitalize_next_word = orig_starts_ascii_upper;
                    } else {
                        suppress_next_space = out.ends_with('\n');
                    }
                }
                CommandAction::DeleteLastClause => {
                    delete_preceding_clause(&mut out);
                    swallow_gap_punct = true;
                    last_was_delete = true;
                    if out.is_empty() {
                        suppress_next_space = true;
                        capitalize_next_word = orig_starts_ascii_upper;
                    } else {
                        suppress_next_space = out.ends_with('\n');
                    }
                }
                CommandAction::DeleteLastSentence => {
                    delete_preceding_sentence(&mut out);
                    swallow_gap_punct = true;
                    last_was_delete = true;
                    if out.is_empty() {
                        suppress_next_space = true;
                        capitalize_next_word = orig_starts_ascii_upper;
                    } else {
                        suppress_next_space = out.ends_with('\n');
                    }
                }
            }
            cursor_byte = tokens[i + span - 1].end;
            i += span;
            continue;
        }

        // 4. Regular word token
        if capitalize_next_word {
            out.push_str(&capitalize_first_ascii_word(tok.raw));
            capitalize_next_word = false;
        } else {
            out.push_str(tok.raw);
        }
        last_was_delete = false;
        cursor_byte = tok.end;
        i += 1;
    }

    if cursor_byte < text.len() {
        let mut tail = &text[cursor_byte..];
        if last_was_delete {
            let trimmed_tail = tail.trim();
            if let Some(first_ch) = trimmed_tail.chars().next()
                && matches!(first_ch, '.' | '?' | '!' | '؟')
                && out.ends_with([',', '،', ';', ':', '؛'])
            {
                out.pop();
                out.push(first_ch);
            } else if !swallow_gap_punct {
                out.push_str(tail);
            }
        } else {
            if swallow_gap_punct {
                tail = strip_leading_stray_punct(tail);
            }
            if suppress_next_space {
                tail = tail.trim_start_matches([' ', '\t']);
            }
            out.push_str(tail);
        }
    } else if last_was_delete && out.ends_with([',', '،', ';', ':', '؛']) {
        out.pop();
    }

    let out = collapse_spaces(&out);
    let out = dedup_punctuation(&out);
    auto_capitalize_sentences(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_last_two_words_only_deletes_preceding_words_and_strips_command() {
        let cfg = SpokenCommandsConfig::default();
        assert_eq!(
            apply_spoken_commands_with_config(
                "I went to the big red store delete the last two words market",
                &cfg
            ),
            "I went to the big market"
        );
        assert_eq!(
            apply_spoken_commands_with_config(
                "Send the draft to Sarah delete last word Alex please",
                &cfg
            ),
            "Send the draft to Alex please"
        );
        assert_eq!(
            apply_spoken_commands_with_config(
                "Alpha beta gamma delta epsilon delete last 3 words omega",
                &cfg
            ),
            "Alpha beta omega"
        );
        assert_eq!(
            apply_spoken_commands_with_config(
                "Hello wrong mistake delete the last two words.",
                &cfg
            ),
            "Hello"
        );
    }

    #[test]
    fn delete_last_sentence_and_scratch_that_work_cleanly() {
        let cfg = SpokenCommandsConfig::default();
        assert_eq!(
            apply_spoken_commands_with_config(
                "First sentence. Wrong second sentence delete last sentence Better second.",
                &cfg
            ),
            "First sentence. Better second."
        );
        assert_eq!(
            apply_spoken_commands_with_config(
                "Start aspirin 81 mg, wrong dose scratch that, start clopidogrel 75 mg.",
                &cfg
            ),
            "Start aspirin 81 mg, start clopidogrel 75 mg."
        );
        assert_eq!(
            apply_spoken_commands_with_config(
                "Start aspirin 81 mg, scratch that, start clopidogrel 75 mg.",
                &cfg
            ),
            "Start clopidogrel 75 mg."
        );
    }

    #[test]
    fn custom_command_packs_and_individual_rule_toggles_work() {
        let mut cfg = SpokenCommandsConfig::default();
        // Disable built-in "comma" individually -> stays literal!
        cfg.toggle_builtin_rule("punctuation", "comma", false);
        assert_eq!(
            apply_spoken_commands_with_config("hello comma world period", &cfg),
            "hello comma world."
        );

        // Add custom macro pack
        cfg.custom_packs.push(CustomCommandPack {
            name: "My Macros".into(),
            enabled: true,
            rules: vec![SpokenCommandRule {
                trigger: "insert signature".into(),
                action: CommandAction::InsertText("\nBest regards,\nBaraa".into()),
                enabled: true,
            }],
        });
        assert_eq!(
            apply_spoken_commands_with_config("Thanks for the update insert signature", &cfg),
            "Thanks for the update\nBest regards,\nBaraa"
        );

        // Disabling custom pack turns off macro cleanly
        cfg.custom_packs[0].enabled = false;
        assert_eq!(
            apply_spoken_commands_with_config("Thanks insert signature", &cfg),
            "Thanks insert signature"
        );
    }

    #[test]
    fn arabic_commands_and_delete_work() {
        let cfg = SpokenCommandsConfig::default();
        assert_eq!(
            apply_spoken_commands_with_config("مرحبا كلمة خطأ احذف آخر كلمتين يا صديقي نقطة", &cfg),
            "مرحبا يا صديقي."
        );
        // Plain Alef without Madda ("اخر") and Eastern Arabic digits ("٣") both work cleanly!
        assert_eq!(
            apply_spoken_commands_with_config("مرحبا كلمة خطأ احذف اخر كلمتين يا صديقي", &cfg),
            "مرحبا يا صديقي"
        );
        assert_eq!(
            apply_spoken_commands_with_config("واحد اثنين ثلاثة أربعة احذف اخر ٣ كلمات خمسة", &cfg),
            "واحد خمسة"
        );
        assert_eq!(
            apply_spoken_commands_with_config("كيف حالك علامة استفهام سطر جديد بخير نقطة", &cfg),
            "كيف حالك؟\nبخير."
        );
        // Disabling Arabic command pack disables Arabic dynamic delete too!
        let mut no_ar = SpokenCommandsConfig::default();
        no_ar.set_builtin_enabled("arabic", false);
        assert_eq!(
            apply_spoken_commands_with_config("واحد اثنين ثلاثة احذف اخر ٢ كلمات", &no_ar),
            "واحد اثنين ثلاثة احذف اخر ٢ كلمات"
        );
    }

    #[test]
    fn contextual_guards_and_rule_overrides_prevent_false_positives() {
        let mut cfg = SpokenCommandsConfig::default();
        // Medical & everyday phrases must NOT convert into punctuation!
        assert_eq!(
            apply_spoken_commands_with_config("Patient has colon cancer and a grace period of two weeks", &cfg),
            "Patient has colon cancer and a grace period of two weeks"
        );
        // Negation guards prevent "don't delete the last two words" from wiping the sentence!
        assert_eq!(
            apply_spoken_commands_with_config("Please don't delete the last two words from the doc", &cfg),
            "Please don't delete the last two words from the doc"
        );
        // Trailing ? / ! after delete command is stripped cleanly (M6)
        assert_eq!(
            apply_spoken_commands_with_config("Hello wrong delete last word? World", &cfg),
            "Hello World"
        );
        // Abbreviations like Dr. don't prematurely stop delete_last_sentence
        assert_eq!(
            apply_spoken_commands_with_config("First line. Dr. Smith arrived late delete last sentence Better note.", &cfg),
            "First line. Better note."
        );
        // Disabling "delete last word" individually truly disables it even when dynamic_delete_words is on!
        cfg.toggle_builtin_rule("editing", "delete last word", false);
        assert_eq!(
            apply_spoken_commands_with_config("Keep this delete last word please", &cfg),
            "Keep this delete last word please"
        );
        // Custom override beats dynamic delete on equal span!
        cfg.custom_packs.push(CustomCommandPack {
            name: "Override".into(),
            enabled: true,
            rules: vec![SpokenCommandRule {
                trigger: "delete last two words".into(),
                action: CommandAction::InsertText("[DEL2]".into()),
                enabled: true,
            }],
        });
        assert_eq!(
            apply_spoken_commands_with_config("Test phrase delete last two words", &cfg),
            "Test phrase [DEL2]"
        );
    }
}
