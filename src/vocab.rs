//! Open-source domain vocabulary, user-creatable packs & hotword specialization engine.
//!
//! Zero personal or opinionated defaults baked in — ships with a clean blank slate and
//! optional starter templates so every user can create, inspect, toggle, and edit their
//! own reusable packs of priority hotwords + `spoken -> written` replacement rules.
//!
//! Feeds active terms directly into:
//! 1. `tinyasr`'s native Aho-Corasick BPE `ContextGraph` decoder biasing,
//! 2. `transcribe-cpp`'s `RunOptions.vocabulary` (for GGUF models supporting it), and
//! 3. Fast deterministic post-processing (exact spelling rules, casing, optional filler cleanup).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplacementRule {
    pub spoken: String,
    pub written: String,
}

/// A user-managed, transparent bundle of priority hotwords and exact replacement rules
/// that can be inspected, edited, and toggled on/off together in one click.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabPack {
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default)]
    pub replacements: Vec<ReplacementRule>,
}

/// Optional generic starter templates (never force-enabled — added only when a user
/// clicks a starter template inside "+ New Pack").
pub struct PackTemplate {
    pub name: &'static str,
    pub terms: &'static [&'static str],
    pub replacements: &'static [(&'static str, &'static str)],
}

pub const STARTER_TEMPLATES: &[PackTemplate] = &[
    PackTemplate {
        name: "Engineering",
        terms: &[
            "Rust",
            "Cargo",
            "TypeScript",
            "Python",
            "Docker",
            "Kubernetes",
            "PostgreSQL",
            "SQLite",
            "GraphQL",
            "JSON",
            "YAML",
            "API",
            "CLI",
            "SSH",
            "Git",
        ],
        replacements: &[
            ("j son", "JSON"),
            ("c l i", "CLI"),
            ("cube control", "kubectl"),
            ("post gres", "PostgreSQL"),
        ],
    },
    PackTemplate {
        name: "Medical",
        terms: &[
            "hypertension",
            "tachycardia",
            "bradycardia",
            "electrocardiogram",
            "hemoglobin",
            "metformin",
            "ibuprofen",
            "amoxicillin",
            "acetaminophen",
            "anaphylaxis",
            "pathology",
            "diagnosis",
            "prognosis",
            "radiology",
            "subcutaneous",
            "intravenous",
        ],
        replacements: &[("m g", "mg"), ("m l", "mL"), ("e k g", "EKG")],
    },
    PackTemplate {
        name: "Finance & Legal",
        terms: &[
            "EBITDA",
            "amortization",
            "fiduciary",
            "indemnification",
            "jurisdiction",
            "arbitration",
            "prospectus",
            "compliance",
            "reconciliation",
            "subpoena",
        ],
        replacements: &[
            ("e bit da", "EBITDA"),
            ("n d a", "NDA"),
            ("s l a", "SLA"),
        ],
    },
];

impl PackTemplate {
    pub fn instantiate(&self) -> VocabPack {
        VocabPack {
            name: self.name.to_string(),
            enabled: true,
            terms: self.terms.iter().map(|s| (*s).to_string()).collect(),
            replacements: self
                .replacements
                .iter()
                .map(|(sp, wr)| ReplacementRule {
                    spoken: (*sp).to_string(),
                    written: (*wr).to_string(),
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct VocabConfig {
    /// User-created transparent vocabulary packs (empty by default for clean open-source UX).
    pub packs: Vec<VocabPack>,
    /// Bias weight for TinyASR's Aho-Corasick `ContextGraph` (default ~2.0, range 0.5..=4.0).
    pub context_bias_score: f32,
    /// Remove English speech fillers (`um`, `uh`, `er`, `hmm`).
    pub remove_fillers: bool,
    /// Standalone user-defined priority hotwords/terms.
    pub custom_terms: Vec<String>,
    /// Standalone deterministic word-boundary replacements (`spoken => written`).
    pub replacements: Vec<ReplacementRule>,
}

impl Default for VocabConfig {
    fn default() -> Self {
        Self {
            packs: Vec::new(),
            context_bias_score: 2.0,
            remove_fillers: false,
            custom_terms: Vec::new(),
            replacements: Vec::new(),
        }
    }
}

impl VocabConfig {
    /// True if any custom hotword, replacement, or enabled pack is currently configured.
    pub fn has_active_bias(&self) -> bool {
        !self.custom_terms.is_empty()
            || !self.replacements.is_empty()
            || self
                .packs
                .iter()
                .any(|p| p.enabled && (!p.terms.is_empty() || !p.replacements.is_empty()))
    }

    /// Collect all active domain hotwords (deduplicated, ordered with standalone terms first,
    /// followed by all enabled user packs).
    pub fn active_phrases(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut push_unique = |s: &str| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return;
            }
            if !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
            {
                out.push(trimmed.to_string());
            }
        };

        for t in &self.custom_terms {
            push_unique(t);
        }
        for r in &self.replacements {
            push_unique(&r.written);
        }
        for pack in &self.packs {
            if pack.enabled {
                for t in &pack.terms {
                    push_unique(t);
                }
                for r in &pack.replacements {
                    push_unique(&r.written);
                }
            }
        }
        out
    }

    /// Collect all active `spoken -> written` replacement rules (standalone + enabled packs).
    pub fn active_replacements(&self) -> Vec<ReplacementRule> {
        let mut rules = self.replacements.clone();
        for pack in &self.packs {
            if pack.enabled {
                rules.extend(pack.replacements.iter().cloned());
            }
        }
        rules
    }

    /// Post-process raw model output with deterministic replacements, optional filler
    /// removal, and whitespace cleanup (preserving Arabic / Unicode cleanly).
    pub fn post_process(&self, input: &str) -> String {
        let mut text = input.trim().to_string();
        if text.is_empty() {
            return text;
        }

        // 1. Apply exact replacement rules (longest spoken phrase first).
        let mut rules = self.active_replacements();
        rules.sort_by_key(|a| std::cmp::Reverse(a.spoken.len()));
        for rule in &rules {
            let spoken = rule.spoken.trim();
            if spoken.is_empty() {
                continue;
            }
            text = replace_word_boundary_ci(&text, spoken, rule.written.trim());
        }

        // 2. Canonical casing for active pack & custom terms on ASCII word boundaries.
        for term in self.active_phrases() {
            if term.is_ascii() && term.chars().any(|c| c.is_ascii_uppercase()) {
                text = replace_word_boundary_ci(&text, &term, &term);
            }
        }

        // 3. Optional English filler-word cleanup.
        if self.remove_fillers {
            for filler in ["uh", "um", "umm", "uhh", "erm", "hmm"] {
                text = remove_standalone_word_ci(&text, filler);
            }
        }

        // 4. Collapse accidental double spaces and tidy punctuation spacing.
        let mut cleaned = String::with_capacity(text.len());
        let mut prev_space = false;
        for ch in text.chars() {
            if ch == ' ' || ch == '\t' {
                if !prev_space {
                    cleaned.push(' ');
                    prev_space = true;
                }
            } else {
                prev_space = false;
                cleaned.push(ch);
            }
        }
        cleaned
            .replace(" ,", ",")
            .replace(" .", ".")
            .replace(" ?", "?")
            .replace(" !", "!")
            .trim()
            .to_string()
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn replace_word_boundary_ci(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let text_chars: Vec<char> = text.chars().collect();
    let needle_lower: Vec<char> = needle.to_lowercase().chars().collect();
    let nlen = needle_lower.len();
    if nlen == 0 || text_chars.len() < nlen {
        return text.to_string();
    }

    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < text_chars.len() {
        if i + nlen <= text_chars.len() {
            let left_ok = i == 0 || !is_word_char(text_chars[i - 1]);
            let right_ok = i + nlen == text_chars.len() || !is_word_char(text_chars[i + nlen]);
            if left_ok && right_ok {
                let mut matches = true;
                for j in 0..nlen {
                    let lc = text_chars[i + j]
                        .to_lowercase()
                        .next()
                        .unwrap_or(text_chars[i + j]);
                    if lc != needle_lower[j] {
                        matches = false;
                        break;
                    }
                }
                if matches {
                    out.push_str(replacement);
                    i += nlen;
                    continue;
                }
            }
        }
        out.push(text_chars[i]);
        i += 1;
    }
    out
}

fn remove_standalone_word_ci(text: &str, word: &str) -> String {
    let replaced = replace_word_boundary_ci(text, word, "");
    replaced.replace(" ,", ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_packs_replacements_and_casing() {
        let mut cfg = VocabConfig {
            remove_fillers: true,
            ..Default::default()
        };
        cfg.packs.push(STARTER_TEMPLATES[0].instantiate()); // Engineering
        let out = cfg.post_process("uh let us inspect j son with cargo and cube control");
        assert_eq!(out, "let us inspect JSON with Cargo and kubectl");

        // Disabling the pack immediately turns off both its terms and rules!
        cfg.packs[0].enabled = false;
        let disabled = cfg.post_process("let us inspect j son with cargo");
        assert_eq!(disabled, "let us inspect j son with cargo");
    }

    #[test]
    fn preserves_arabic_text_untouched() {
        let cfg = VocabConfig::default();
        let out = cfg.post_process("  السلام عليكم ورحمة الله  ");
        assert_eq!(out, "السلام عليكم ورحمة الله");
    }
}
