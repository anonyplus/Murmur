//! Real-time live Unicode textbox streamer for Windows (`SendInput` + `KEYEVENTF_UNICODE`)
//! with strict focus/tab/editability locking, held-modifier safety, anti-churn web-editor
//! pacing, and mid-paragraph cursor protection.
//!
//! Engineered for real-world dictation resilience:
//! - **Tagged Synthetic Input (`MURMUR_EXTRA_INFO`):** Every `SendInput` event carries
//!   our signature so the passive input observer distinguishes physical user input from
//!   Murmur's own injected characters.
//! - **Strict Window + Browser Tab + UIA Editable Lock (`focus_lock`):** Locks onto the
//!   original `(hwnd, normalized_title, focus_hwnd, uia_editable)`. Opening another browser
//!   tab or clicking outside a textbox onto a webpage/video/button pauses immediately so
//!   Murmur never migrates across tabs or fires stray app shortcuts.
//! - **Guarded Micro-Chunk Injection (Zero `Ctrl+<key>` Accidents):** Checks physical
//!   `Ctrl`/`Alt`/`Win` state and focus validity before *every* 8-character micro-chunk.
//!   Holding `Ctrl` while speaking never triggers `Ctrl+D`, `Ctrl+Backspace`, or `Ctrl+Enter`.
//! - **Epoch-Guarded Anchor Sealing (Zero Repeated Phrases):** Uses a monotonic `seal_epoch`
//!   across the lock-free `SendInput` boundary so manual edits never wedge `record_emitted`
//!   or replay the same tail multiple times.
//! - **Mid-Paragraph Cursor Protection:** In native Win32 `Edit`/`RichEdit` controls, appends
//!   seamlessly at the saved end offset without disturbing a moved caret. In browser/Electron
//!   editors, detaches safely to background continuation + clipboard instead of dumping catch-up
//!   words into the middle of a paragraph.

use crate::focus_lock::{
    FocusVerdict, TargetLock, capture_target_lock, check_focus_lock, fast_window_and_tab_ok,
    invalidate_uia_cache, win32_edit_get_sel, win32_edit_replace_at_offset,
    win32_edit_text_len_u16,
};
use crate::paste;
use crate::settings::PasteMethod;
use parking_lot::Mutex;
use std::time::{Duration, Instant};

/// Unique `dwExtraInfo` tag stamped onto every synthetic `SendInput` event from `LiveTyper`.
/// `"MMLT"` in ASCII (`0x4D4D_4C54`).
pub const MURMUR_EXTRA_INFO: usize = 0x4D4D_4C54;

const MAX_LIVE_BACKSPACES: usize = 56;
const MAX_FINAL_BACKSPACES: usize = 48;
const MAX_UNANCHORED_FINAL_BACKSPACES: usize = 140;
const AUTO_FREEZE_THRESHOLD_CHARS: usize = 68;
const MUTABLE_TAIL_KEEP_CHARS: usize = 34;
/// Delay before issuing multi-character tentative backspaces during active recording so
/// heavy React/Lexical editors (Perplexity, Notion, Docs) aren't flooded with DOM churn.
const TENTATIVE_BACKSPACE_HOLD: Duration = Duration::from_millis(200);
/// Threshold at which `finalize()` prefers a single clipboard paste over char-by-char typing.
const FAST_FINAL_PASTE_CHARS: usize = 56;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinalizeOutcome {
    /// Finalized cleanly into the locked target textbox (`injected_chars` newly sent).
    Delivered { injected_chars: usize },
    /// Target changed, cursor moved mid-paragraph, or modifiers stayed held — never injected
    /// into the wrong place; caller should copy to clipboard & show the concise status note.
    Detached {
        text_to_copy: String,
        reason: &'static str,
    },
    /// Nothing was ever live-typed during this session (caller may deliver normally if target valid).
    NotTyped,
}

/// Pure diff computation: given `emitted` (already typed in the textbox) and `desired`
/// (the latest tail text), returns `(backspaces_needed, suffix_to_type)`.
pub fn compute_lcp_diff<'a>(emitted: &str, desired: &'a str) -> (usize, &'a str) {
    let mut common_chars = 0usize;
    let mut desired_byte_idx = 0usize;
    let mut e_it = emitted.chars();
    let mut d_it = desired.char_indices();

    while let (Some(ec), Some((di, dc))) = (e_it.next(), d_it.next()) {
        if ec == dc {
            common_chars += 1;
            desired_byte_idx = di + dc.len_utf8();
        } else {
            break;
        }
    }

    let emitted_chars = emitted.chars().count();
    let backspaces = emitted_chars.saturating_sub(common_chars);
    let suffix = &desired[desired_byte_idx..];
    (backspaces, suffix)
}

/// Apply a partial `(backspaces_sent, suffix_chars_sent)` update to `prev_tail` so an aborted
/// mid-chunk injection (e.g., user pressed `Ctrl` halfway through) keeps exact state parity.
pub fn apply_partial_tail(
    prev_tail: &str,
    backspaces_sent: usize,
    suffix: &str,
    suffix_chars_sent: usize,
) -> String {
    let total_prev = prev_tail.chars().count();
    let keep = total_prev.saturating_sub(backspaces_sent);
    let mut out: String = prev_tail.chars().take(keep).collect();
    for ch in suffix.chars().take(suffix_chars_sent) {
        out.push(ch);
    }
    out
}

/// Join committed and tentative streaming spans with clean single-space separation.
pub fn combine_live_text(committed: &str, tentative: &str) -> String {
    let c = committed.trim();
    let t = tentative.trim();
    match (c.is_empty(), t.is_empty()) {
        (true, true) => String::new(),
        (false, true) => c.to_string(),
        (true, false) => t.to_string(),
        (false, false) => {
            if t.starts_with(|ch: char| {
                matches!(ch, '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،')
            }) {
                format!("{c}{t}")
            } else {
                format!("{c} {t}")
            }
        }
    }
}

#[derive(Debug, Clone)]
struct WordSpan {
    norm: String,
    end_byte: usize,
}

fn tokenize_words(s: &str) -> Vec<WordSpan> {
    let mut out = Vec::new();
    let mut norm = String::new();
    let mut in_word = false;
    let mut last_end = 0usize;

    for (idx, ch) in s.char_indices() {
        if ch.is_alphanumeric() {
            in_word = true;
            for lc in ch.to_lowercase() {
                norm.push(lc);
            }
            last_end = idx + ch.len_utf8();
        } else if in_word && (ch == '\'' || ch == '’' || ch == '-') {
            last_end = idx + ch.len_utf8();
        } else if in_word {
            if !norm.is_empty() {
                out.push(WordSpan {
                    norm: std::mem::take(&mut norm),
                    end_byte: last_end,
                });
            }
            in_word = false;
        }
    }
    if in_word && !norm.is_empty() {
        out.push(WordSpan {
            norm,
            end_byte: last_end,
        });
    }
    out
}

/// Locate the UTF-8 byte offset in `desired` immediately after `anchor_spoken`, resilient
/// to ASR re-capitalizing, punctuation edits, OR multi-word shifts across long recordings.
pub fn locate_anchor_end(anchor_spoken: &str, desired: &str) -> Option<usize> {
    let anchor = anchor_spoken.trim();
    if anchor.is_empty() {
        return Some(0);
    }

    if desired.starts_with(anchor) {
        let mut end_b = anchor.len();
        let at_word_boundary = desired[end_b..]
            .chars()
            .next()
            .map(|ch| !ch.is_alphanumeric())
            .unwrap_or(true);
        if at_word_boundary {
            while let Some(ch) = desired[end_b..].chars().next() {
                if matches!(ch, '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،') {
                    end_b += ch.len_utf8();
                } else {
                    break;
                }
            }
            return Some(end_b);
        }
    }

    let a_words = tokenize_words(anchor);
    if a_words.is_empty() {
        return Some(0);
    }
    let d_words = tokenize_words(desired);
    if d_words.is_empty() {
        return None;
    }

    let n = a_words.len();

    let advance_punct = |mut end_b: usize| -> usize {
        while let Some(ch) = desired[end_b..].chars().next() {
            if matches!(ch, '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،') {
                end_b += ch.len_utf8();
            } else {
                break;
            }
        }
        end_b
    };

    for k in [4usize, 3, 2] {
        if n < k || d_words.len() < k {
            continue;
        }
        let target_start = n - k;
        let radius = if k >= 3 { d_words.len() } else { 40 };
        let lo = target_start.saturating_sub(radius);
        let hi = (target_start + radius).min(d_words.len() - k);
        let mut best: Option<(usize, usize)> = None;
        for i in lo..=hi {
            let mut matched = true;
            for j in 0..k {
                if d_words[i + j].norm != a_words[target_start + j].norm {
                    matched = false;
                    break;
                }
            }
            if matched {
                let dist = i.abs_diff(target_start);
                if best.map(|(bd, _)| dist < bd).unwrap_or(true) {
                    best = Some((dist, i + k - 1));
                }
            }
        }
        if let Some((_, end_idx)) = best {
            return Some(advance_punct(d_words[end_idx].end_byte));
        }
    }

    for skip in 1..=4usize {
        for k in [3usize, 2] {
            if n < k + skip || d_words.len() < k {
                continue;
            }
            let target_start = n - k - skip;
            let radius = if k >= 3 { d_words.len() } else { 32 };
            let lo = target_start.saturating_sub(radius);
            let hi = (target_start + radius).min(d_words.len() - k);
            let mut best: Option<(usize, usize)> = None;
            for i in lo..=hi {
                let mut matched = true;
                for j in 0..k {
                    if d_words[i + j].norm != a_words[target_start + j].norm {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    let dist = i.abs_diff(target_start);
                    let stepped_end = (i + k - 1 + skip).min(d_words.len() - 1);
                    if best.map(|(bd, _)| dist < bd).unwrap_or(true) {
                        best = Some((dist, stepped_end));
                    }
                }
            }
            if let Some((_, end_idx)) = best {
                return Some(advance_punct(d_words[end_idx].end_byte));
            }
        }
    }

    let target_last = n - 1;
    let lo = target_last.saturating_sub(3);
    let hi = (target_last + 3).min(d_words.len() - 1);
    let last_norm = &a_words[target_last].norm;
    let mut best1: Option<(usize, usize)> = None;
    for (i, word) in d_words.iter().enumerate().take(hi + 1).skip(lo) {
        let exact = &word.norm == last_norm;
        let prefix_match = !exact
            && last_norm.chars().count() >= 3
            && word.norm.chars().count() >= 3
            && (word.norm.starts_with(last_norm.as_str())
                || last_norm.starts_with(word.norm.as_str()));
        if exact || prefix_match {
            let dist = i.abs_diff(target_last) + usize::from(!exact);
            if best1.map(|(bd, _)| dist < bd).unwrap_or(true) {
                best1 = Some((dist, i));
            }
        }
    }
    if let Some((_, end_idx)) = best1 {
        return Some(advance_punct(d_words[end_idx].end_byte));
    }

    None
}

fn proportional_anchor_recovery(anchor_spoken: &str, desired: &str) -> Option<usize> {
    let a_words = tokenize_words(anchor_spoken);
    let d_words = tokenize_words(desired);
    if a_words.len() < 3 || d_words.len() <= a_words.len() + 1 {
        return None;
    }
    let shared = a_words
        .iter()
        .filter(|aw| d_words.iter().any(|dw| dw.norm == aw.norm))
        .count();
    if shared < 2 {
        return None;
    }
    let idx = (a_words.len() - 1).min(d_words.len() - 1);
    let mut end_b = d_words[idx].end_byte;
    while let Some(ch) = desired[end_b..].chars().next() {
        if matches!(ch, '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،') {
            end_b += ch.len_utf8();
        } else {
            break;
        }
    }
    Some(end_b)
}

fn format_tail_slice(raw_slice: &str, prepend_space_when_word: bool) -> String {
    let trimmed = raw_slice.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let starts_with_punct = trimmed.starts_with(|ch: char| {
        matches!(ch, '.' | ',' | '?' | '!' | ';' | ':' | '؟' | '،')
    });
    if prepend_space_when_word && !starts_with_punct {
        format!(" {trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn split_prefix_for_freeze(tail: &str, keep_chars: usize) -> Option<(&str, &str)> {
    let total = tail.chars().count();
    if total <= keep_chars + 8 {
        return None;
    }
    let target_freeze = total - keep_chars;
    let mut best_space_byte: Option<usize> = None;
    for (char_pos, (byte_idx, ch)) in tail.char_indices().enumerate() {
        if ch.is_whitespace() && char_pos >= 8 {
            if char_pos <= target_freeze {
                best_space_byte = Some(byte_idx);
            } else if best_space_byte.is_none() {
                best_space_byte = Some(byte_idx);
                break;
            } else {
                break;
            }
        }
    }
    let split = best_space_byte?;
    let frozen = tail[..split].trim();
    let remain = &tail[split..];
    if frozen.is_empty() || remain.trim().is_empty() {
        return None;
    }
    Some((frozen, remain))
}

#[derive(Debug)]
struct PlannedUpdate {
    lock: TargetLock,
    epoch: u64,
    backspaces: usize,
    suffix: String,
    new_tail: String,
    desired_full: String,
    use_win32_out_of_caret: Option<u32>,
}

#[derive(Debug)]
struct TyperInner {
    main_hwnd: isize,
    target_lock: Option<TargetLock>,
    feature_enabled: bool,
    /// Spoken prefix that is frozen and MUST NEVER be backspaced over.
    anchor_spoken: String,
    /// Whether the next spoken word immediately after `anchor_spoken` needs a leading space.
    anchor_needs_space: bool,
    /// Short mutable tail currently emitted in the target control after `anchor_spoken`.
    emitted_tail: String,
    /// Exact full ASR string already typed into the target control.
    typed_asr: String,
    /// Most recent full ASR string received from live streaming.
    latest_asr: String,
    /// Buffered latest ASR waiting to resume once focus/modifiers/churn settle.
    pending: Option<String>,
    /// Monotonic counter bumped on EVERY seal event so the lock-free `SendInput` window
    /// never mistakes a pre-existing `awaiting_post_seal_speech` for a mid-injection edit!
    seal_epoch: u64,
    /// True whenever focus is currently away from the locked `(hwnd, tab, editable control)`.
    paused_away: bool,
    last_verdict: FocusVerdict,
    /// True once the user physically clicked or pressed a focus-changing key inside the
    /// target window, enabling strict control identity checking without false-triggering
    /// on React/Lexical internal DOM re-mounts.
    strict_control_identity: bool,
    /// True right after a manual inline edit inside the target until new speech is emitted.
    awaiting_post_seal_speech: bool,
    /// True when the user moved their cursor mid-paragraph in a browser/Electron editor
    /// AFTER dictation already typed text -> keep transcribing in background instead of
    /// injecting into the middle of the paragraph!
    detached_caret_moved: bool,
    /// For native Win32 `Edit`/`RichEdit` controls: UTF-16 offset of the end of dictation,
    /// allowing seamless out-of-caret appends even if the user edits mid-paragraph!
    win32_edit_end_u16: Option<u32>,
    win32_edit_total_len_u16: Option<u32>,
    win32_out_of_caret: bool,
    /// Anti-churn gate for multi-character tentative backspaces on web editors.
    deferred_churn: Option<(String, Instant)>,
    user_intervened: bool,
    any_typed: bool,
    anchor_miss_streak: u32,
}

impl TyperInner {
    fn target_hwnd(&self) -> isize {
        self.target_lock.as_ref().map_or(0, |l| l.hwnd)
    }

    fn seal_anchor_on_typed(&mut self, needs_space_before_next: bool) {
        if !self.typed_asr.trim().is_empty() {
            self.anchor_spoken = self.typed_asr.trim().to_string();
        } else if !self.emitted_tail.trim().is_empty() {
            self.anchor_spoken = combine_live_text(&self.anchor_spoken, &self.emitted_tail);
        }
        self.emitted_tail.clear();
        self.anchor_needs_space = needs_space_before_next;
        self.seal_epoch = self.seal_epoch.wrapping_add(1);
        self.deferred_churn = None;
        if !self.latest_asr.trim().is_empty() && self.latest_asr.trim() != self.anchor_spoken {
            self.pending = Some(self.latest_asr.clone());
        }
    }

    fn seal_anchor_at_latest(&mut self, needs_space_before_next: bool) {
        // When `pending` holds un-typed/anti-churn-deferred words, seal strictly on what was
        // actually typed (`typed_asr`) so buffered speech is never silently discarded!
        let source = if self.pending.is_some() && !self.typed_asr.trim().is_empty() {
            self.typed_asr.trim().to_string()
        } else if !self.latest_asr.trim().is_empty() {
            self.latest_asr.trim().to_string()
        } else if !self.typed_asr.trim().is_empty() {
            self.typed_asr.trim().to_string()
        } else if !self.emitted_tail.trim().is_empty() {
            combine_live_text(&self.anchor_spoken, &self.emitted_tail)
        } else {
            String::new()
        };
        self.anchor_spoken = source;
        self.typed_asr = self.anchor_spoken.clone();
        self.emitted_tail.clear();
        self.pending = None;
        self.anchor_needs_space = needs_space_before_next;
        self.awaiting_post_seal_speech = true;
        self.seal_epoch = self.seal_epoch.wrapping_add(1);
        self.deferred_churn = None;
    }

    fn plan_tail_update(
        &mut self,
        desired: &str,
        max_backspaces: usize,
        allow_churn_defer: bool,
        now: Instant,
    ) -> Option<(usize, String, String)> {
        self.latest_asr = desired.to_string();

        // If a spoken delete command ("delete the last two words" / "scratch that") shortened
        // the transcript back across an auto-frozen `anchor_spoken` (with NO manual user edits),
        // unfreeze the anchor and diff directly against full emitted text so those words delete!
        if !self.user_intervened && !self.anchor_spoken.is_empty() {
            let full_emitted = combine_live_text(&self.anchor_spoken, &self.emitted_tail);
            if desired.len() < full_emitted.len()
                && !desired.starts_with(self.anchor_spoken.as_str())
            {
                let (full_bs, full_suf) = compute_lcp_diff(&full_emitted, desired);
                if full_bs <= max_backspaces {
                    self.anchor_spoken.clear();
                    self.anchor_needs_space = false;
                    self.emitted_tail = full_emitted;
                    self.anchor_miss_streak = 0;
                    self.deferred_churn = None;
                    return Some((full_bs, full_suf.to_string(), desired.to_string()));
                }
            }
        }

        let desired_tail = if self.anchor_spoken.is_empty() {
            self.anchor_miss_streak = 0;
            desired.to_string()
        } else if let Some(split_byte) = locate_anchor_end(&self.anchor_spoken, desired) {
            self.anchor_miss_streak = 0;
            let raw_after = &desired[split_byte..];
            format_tail_slice(raw_after, self.anchor_needs_space)
        } else {
            self.anchor_miss_streak = self.anchor_miss_streak.saturating_add(1);
            if self.anchor_miss_streak >= 2
                && let Some(rec_byte) = proportional_anchor_recovery(&self.anchor_spoken, desired)
            {
                self.anchor_miss_streak = 0;
                log::info!("LiveTyper anchor self-healed after boundary revision");
                let raw_after = &desired[rec_byte..];
                format_tail_slice(raw_after, self.anchor_needs_space)
            } else {
                return None;
            }
        };

        if self.emitted_tail == desired_tail {
            self.deferred_churn = None;
            return None;
        }

        let (backspaces, suffix) = compute_lcp_diff(&self.emitted_tail, &desired_tail);
        if backspaces == 0 && suffix.is_empty() {
            self.deferred_churn = None;
            return None;
        }

        // Anti-churn damper for web editors (Perplexity/Lexical/Notion): pure appends and
        // tiny 1-2 char fixes go through immediately; multi-character tentative rewrites wait
        // briefly (~200 ms) so flickering hypotheses don't spam backspaces on every 160 ms frame.
        if allow_churn_defer && backspaces >= 3 {
            let ready = match self.deferred_churn {
                Some((ref prev_d, since)) if prev_d == desired => {
                    now.saturating_duration_since(since) >= TENTATIVE_BACKSPACE_HOLD
                }
                _ => false,
            };
            if !ready {
                self.deferred_churn = Some((desired.to_string(), now));
                self.pending = Some(desired.to_string());
                return None;
            }
        }
        self.deferred_churn = None;

        if backspaces <= max_backspaces {
            return Some((backspaces, suffix.to_string(), desired_tail));
        }

        if let Some(resync_byte) = locate_anchor_end(&self.emitted_tail, &desired_tail) {
            let extra = &desired_tail[resync_byte..];
            let formatted = format_tail_slice(extra, true);
            if !formatted.is_empty() {
                self.anchor_spoken = combine_live_text(&self.anchor_spoken, &self.emitted_tail);
                self.anchor_needs_space = true;
                self.emitted_tail.clear();
                return Some((0, formatted.clone(), formatted));
            }
        }

        None
    }

    fn record_emitted(&mut self, desired_full: &str, new_tail: String) {
        self.emitted_tail = new_tail;
        self.typed_asr = desired_full.to_string();
        if !self.emitted_tail.is_empty() {
            self.any_typed = true;
            self.awaiting_post_seal_speech = false;
        }
        self.maybe_auto_freeze_tail();
    }

    fn record_partial_emitted(
        &mut self,
        backspaces_sent: usize,
        suffix: &str,
        chars_sent: usize,
        desired_full: &str,
    ) {
        if backspaces_sent == 0 && chars_sent == 0 {
            self.pending = Some(desired_full.to_string());
            return;
        }
        let next_tail = apply_partial_tail(&self.emitted_tail, backspaces_sent, suffix, chars_sent);
        self.emitted_tail = next_tail;
        if chars_sent > 0 {
            self.any_typed = true;
            self.awaiting_post_seal_speech = false;
        }
        self.pending = Some(desired_full.to_string());
    }

    fn maybe_auto_freeze_tail(&mut self) {
        if self.emitted_tail.chars().count() < AUTO_FREEZE_THRESHOLD_CHARS {
            return;
        }
        if let Some((frozen, remain)) =
            split_prefix_for_freeze(&self.emitted_tail, MUTABLE_TAIL_KEEP_CHARS)
        {
            self.anchor_spoken = combine_live_text(&self.anchor_spoken, frozen);
            self.anchor_needs_space = remain.starts_with(char::is_whitespace);
            self.emitted_tail = remain.to_string();
        }
    }

    /// Compute the un-typed continuation text to copy to clipboard when detached mid-session.
    fn continuation_for_clipboard(&self, final_text: &str) -> String {
        if !self.any_typed || self.typed_asr.trim().is_empty() {
            return final_text.trim().to_string();
        }
        if let Some(split) = locate_anchor_end(&self.typed_asr, final_text) {
            let tail = final_text[split..].trim();
            if !tail.is_empty() {
                return tail.to_string();
            }
        }
        final_text.trim().to_string()
    }
}

pub struct LiveTyper {
    inner: Mutex<TyperInner>,
}

impl LiveTyper {
    #[allow(dead_code)]
    pub fn begin(enabled: bool, main_hwnd: isize) -> Self {
        Self::begin_for_target(enabled, enabled, main_hwnd)
    }

    /// Arm `LiveTyper` for a dictation session.
    /// Always captures `target_lock` when `capture_lock` is true (external target) even if
    /// `live_stream_enabled` is false so batch-paste mode enforces full window/tab/textbox locking!
    pub fn begin_for_target(live_stream_enabled: bool, capture_lock: bool, main_hwnd: isize) -> Self {
        let fg = foreground_hwnd();
        let target_lock = if capture_lock && fg != 0 && fg != main_hwnd && !is_shell_chrome_hwnd(fg)
        {
            let lock = capture_target_lock(fg);
            let win32_end = if lock.is_win32_edit {
                win32_edit_get_sel(lock.focus_hwnd).map(|(_, e)| e)
            } else {
                None
            };
            let win32_len = if lock.is_win32_edit {
                win32_edit_text_len_u16(lock.focus_hwnd)
            } else {
                None
            };
            log::info!(
                "LiveTyper locked onto HWND 0x{fg:X} (tab='{}', editable={:?}, win32_edit={}, live={})",
                lock.normalized_title,
                lock.uia.as_ref().and_then(|u| u.editable),
                lock.is_win32_edit,
                live_stream_enabled
            );
            Some((lock, win32_end, win32_len))
        } else {
            if capture_lock {
                log::info!(
                    "LiveTyper armed (waiting for external editable focus; fg=0x{fg:X}, main=0x{main_hwnd:X})"
                );
            }
            None
        };

        let (lock, win32_end, win32_len) = match target_lock {
            Some((l, end, len)) => (Some(l), end, len),
            None => (None, None, None),
        };
        let init_verdict = match &lock {
            None => FocusVerdict::DifferentWindow,
            Some(l) if !l.is_terminal && l.uia.as_ref().and_then(|u| u.editable) == Some(false) => {
                FocusVerdict::NotEditable
            }
            Some(_) => FocusVerdict::Valid,
        };

        Self {
            inner: Mutex::new(TyperInner {
                main_hwnd,
                paused_away: init_verdict != FocusVerdict::Valid,
                last_verdict: init_verdict,
                target_lock: lock,
                feature_enabled: live_stream_enabled,
                anchor_spoken: String::new(),
                anchor_needs_space: false,
                emitted_tail: String::new(),
                typed_asr: String::new(),
                latest_asr: String::new(),
                pending: None,
                seal_epoch: 0,
                strict_control_identity: false,
                awaiting_post_seal_speech: false,
                detached_caret_moved: false,
                win32_edit_end_u16: win32_end,
                win32_edit_total_len_u16: win32_len,
                win32_out_of_caret: false,
                deferred_churn: None,
                user_intervened: false,
                any_typed: false,
                anchor_miss_streak: 0,
            }),
        }
    }

    pub fn target_is_terminal(&self) -> bool {
        self.inner
            .lock()
            .target_lock
            .as_ref()
            .is_some_and(|l| l.is_terminal)
    }

    pub fn target_hwnd(&self) -> isize {
        self.inner.lock().target_hwnd()
    }

    pub fn has_typed(&self) -> bool {
        self.inner.lock().any_typed
    }

    /// Concise live status hint for the floating indicator chip when typing is paused/detached.
    pub fn status_hint(&self) -> Option<&'static str> {
        let g = self.inner.lock();
        if !g.feature_enabled {
            return None;
        }
        if g.detached_caret_moved {
            return Some("Cursor moved · background");
        }
        if g.paused_away {
            return match g.last_verdict {
                FocusVerdict::DifferentTab => Some("Paused · tab changed"),
                FocusVerdict::NotEditable => Some("Paused · not a textbox"),
                FocusVerdict::DifferentControl => Some("Paused · different field"),
                FocusVerdict::DifferentWindow => Some("Paused · window changed"),
                FocusVerdict::Valid => None,
            };
        }
        if are_command_modifiers_held() && g.pending.is_some() {
            return Some("Waiting for Ctrl/Alt release");
        }
        None
    }

    /// True ONLY when the original locked window, tab, and an editable control are currently focused.
    pub fn external_target_ready_for_paste(&self) -> Result<(), &'static str> {
        let fg = foreground_hwnd();
        let g = self.inner.lock();
        if fg == 0 || fg == g.main_hwnd || is_shell_chrome_hwnd(fg) {
            return Err("Copied to clipboard (no external window focused)");
        }
        if let Some(ref lock) = g.target_lock {
            let verdict = check_focus_lock(lock, fg, true, g.strict_control_identity);
            return match verdict {
                FocusVerdict::Valid => Ok(()),
                FocusVerdict::DifferentTab => Err("Copied to clipboard (tab changed)"),
                FocusVerdict::NotEditable => Err("Copied to clipboard (focus not editable)"),
                FocusVerdict::DifferentControl => Err("Copied to clipboard (textbox changed)"),
                FocusVerdict::DifferentWindow => Err("Copied to clipboard (window changed)"),
            };
        }
        // Started from Murmur's dashboard without an external lock: check editability before pasting!
        let probe = capture_target_lock(fg);
        if !probe.is_terminal && probe.uia.as_ref().and_then(|u| u.editable) == Some(false) {
            return Err("Copied to clipboard (focus not editable)");
        }
        Ok(())
    }

    /// Called by the passive physical input observer on real user keystrokes or mouse clicks.
    ///
    /// - Clicks or keystrokes while away in another window/tab are ignored so switching away
    ///   never corrupts our anchor or drops queued words.
    /// - Caret navigation (`is_caret_navigation`: mouse click or Arrow/Home/End/PgUp/PgDn)
    ///   after text has already been typed protects the middle of the paragraph:
    ///   - On native Win32 `Edit`/`RichEdit` controls: enables out-of-caret append at the end!
    ///   - On web/Electron editors: detaches live injection cleanly to background continuation!
    /// - Plain inline typing seals cleanly at `latest_asr` (bumping `seal_epoch`!) so Murmur
    ///   never backspaces over manually typed characters.
    pub fn on_user_manual_edit(
        &self,
        ended_with_whitespace: bool,
        is_mouse_click: bool,
        is_caret_navigation: bool,
    ) {
        invalidate_uia_cache();
        let fg = foreground_hwnd();
        let mut g = self.inner.lock();
        if !g.feature_enabled {
            return;
        }
        let Some(lock) = g.target_lock.clone() else {
            return;
        };
        if fg != lock.hwnd || !fast_window_and_tab_ok(&lock, fg) {
            g.paused_away = true;
            g.last_verdict = if fg != lock.hwnd {
                FocusVerdict::DifferentWindow
            } else {
                FocusVerdict::DifferentTab
            };
            return;
        }

        if is_mouse_click || is_caret_navigation {
            g.strict_control_identity = true;
        }

        // If nothing has been typed yet (e.g. user pressed hotkey on a blank page, then clicked
        // into the prompt textbox), refresh the lock onto that newly focused editable control!
        if !g.any_typed {
            let fresh = capture_target_lock(fg);
            let editable = fresh.is_terminal
                || fresh.uia.as_ref().and_then(|u| u.editable) != Some(false);
            if editable {
                let end_u16 = if fresh.is_win32_edit {
                    win32_edit_get_sel(fresh.focus_hwnd).map(|(_, e)| e)
                } else {
                    None
                };
                g.win32_edit_end_u16 = end_u16;
                g.target_lock = Some(fresh);
                g.paused_away = false;
                g.last_verdict = FocusVerdict::Valid;
                g.strict_control_identity = false;
            }
            return;
        }

        if g.paused_away {
            return;
        }

        // Check whether a mouse click moved focus OUTSIDE the textbox (to a button/page/different field)
        if is_mouse_click {
            let verdict = check_focus_lock(&lock, fg, true, true);
            if verdict != FocusVerdict::Valid {
                g.paused_away = true;
                g.last_verdict = verdict;
                log::info!("LiveTyper paused after click ({verdict:?})");
                return;
            }
        }

        if is_caret_navigation {
            if lock.is_win32_edit && g.win32_edit_end_u16.is_some() {
                g.win32_edit_total_len_u16 = win32_edit_text_len_u16(lock.focus_hwnd);
                g.win32_out_of_caret = true;
                g.user_intervened = true;
                log::info!("LiveTyper switched to out-of-caret Win32 Edit append");
                return;
            }
            g.detached_caret_moved = true;
            g.user_intervened = true;
            g.seal_anchor_on_typed(true);
            log::info!("LiveTyper detached to background after mid-paragraph cursor move");
            return;
        }

        // If user types/deletes mid-paragraph while Win32 out-of-caret mode is active, shift
        // `win32_edit_end_u16` by exact UTF-16 length delta (or detach cleanly if unavailable).
        if g.win32_out_of_caret {
            if let (Some(prev_len), Some(cur_len), Some(cur_end)) = (
                g.win32_edit_total_len_u16,
                win32_edit_text_len_u16(lock.focus_hwnd),
                g.win32_edit_end_u16,
            ) {
                let delta = cur_len as i64 - prev_len as i64;
                let shifted = (cur_end as i64 + delta).clamp(0, cur_len as i64) as u32;
                g.win32_edit_end_u16 = Some(shifted);
                g.win32_edit_total_len_u16 = Some(cur_len);
                return;
            }
            g.detached_caret_moved = true;
            g.seal_anchor_on_typed(true);
            return;
        }

        let needs_space = !ended_with_whitespace;
        g.seal_anchor_at_latest(needs_space);
        g.user_intervened = true;
        log::debug!(
            "LiveTyper sealed anchor on manual typing (epoch={}, needs_space={needs_space})",
            g.seal_epoch
        );
    }

    fn resolve_target_locked(g: &mut TyperInner, force_fresh_uia: bool) -> bool {
        if g.detached_caret_moved {
            return false;
        }
        let fg = foreground_hwnd();
        if fg == 0 || fg == g.main_hwnd || is_shell_chrome_hwnd(fg) {
            if g.target_lock.is_some() {
                g.paused_away = true;
                g.last_verdict = FocusVerdict::DifferentWindow;
            }
            return false;
        }

        if g.target_lock.is_none() {
            let lock = capture_target_lock(fg);
            if !lock.is_terminal && lock.uia.as_ref().and_then(|u| u.editable) == Some(false) {
                g.paused_away = true;
                g.last_verdict = FocusVerdict::NotEditable;
                return false;
            }
            if lock.is_win32_edit {
                g.win32_edit_end_u16 = win32_edit_get_sel(lock.focus_hwnd).map(|(_, e)| e);
            }
            log::info!(
                "LiveTyper locked onto first external editable HWND 0x{fg:X} ('{}')",
                lock.normalized_title
            );
            g.target_lock = Some(lock);
            g.paused_away = false;
            g.last_verdict = FocusVerdict::Valid;
            return true;
        }

        // If started on a non-editable element before anything was typed, allow latching when
        // focus moves into an editable textbox in the same window.
        if !g.any_typed && g.last_verdict == FocusVerdict::NotEditable {
            let same_win = g.target_lock.as_ref().is_some_and(|l| l.hwnd == fg);
            if same_win {
                let fresh = capture_target_lock(fg);
                if fresh.is_terminal
                    || fresh.uia.as_ref().and_then(|u| u.editable) != Some(false)
                {
                    if fresh.is_win32_edit {
                        g.win32_edit_end_u16 =
                            win32_edit_get_sel(fresh.focus_hwnd).map(|(_, e)| e);
                    }
                    g.target_lock = Some(fresh);
                    g.paused_away = false;
                    g.last_verdict = FocusVerdict::Valid;
                    return true;
                }
            }
        }

        let verdict = {
            let lock = g.target_lock.as_ref().unwrap();
            check_focus_lock(lock, fg, force_fresh_uia, g.strict_control_identity)
        };
        g.last_verdict = verdict;

        if verdict == FocusVerdict::Valid {
            if g.paused_away {
                let needs_space = !g.typed_asr.trim().is_empty();
                g.seal_anchor_on_typed(needs_space);
                g.paused_away = false;
                log::info!(
                    "LiveTyper resumed on locked HWND 0x{fg:X} (pending={})",
                    g.pending.is_some()
                );
            }
            true
        } else {
            g.paused_away = true;
            false
        }
    }

    fn execute_planned_update(&self, plan: PlannedUpdate) {
        // Out-of-caret native Win32 Edit path (zero keystrokes, exact UTF-16 code units!)
        if let Some(end_u16) = plan.use_win32_out_of_caret {
            let bs_u16 = {
                let g = self.inner.lock();
                utf16_len_of_last_chars(&g.emitted_tail, plan.backspaces).min(end_u16)
            };
            let start_u16 = end_u16.saturating_sub(bs_u16);
            if let Some(new_end) = win32_edit_replace_at_offset(
                plan.lock.focus_hwnd,
                start_u16,
                end_u16,
                &plan.suffix,
            ) {
                let mut g = self.inner.lock();
                if g.seal_epoch == plan.epoch {
                    g.win32_edit_end_u16 = Some(new_end);
                    g.win32_edit_total_len_u16 = win32_edit_text_len_u16(plan.lock.focus_hwnd);
                    g.record_emitted(&plan.desired_full, plan.new_tail);
                }
            }
            return;
        }

        let outcome = inject_diff_win32_guarded(plan.backspaces, &plan.suffix, &plan.lock);
        let mut g = self.inner.lock();
        if g.seal_epoch != plan.epoch {
            return;
        }
        if outcome.completed {
            if plan.lock.is_win32_edit {
                g.win32_edit_end_u16 = win32_edit_get_sel(plan.lock.focus_hwnd).map(|(_, e)| e);
                g.win32_edit_total_len_u16 = win32_edit_text_len_u16(plan.lock.focus_hwnd);
            }
            g.record_emitted(&plan.desired_full, plan.new_tail);
        } else {
            g.record_partial_emitted(
                outcome.backspaces_sent,
                &plan.suffix,
                outcome.chars_sent,
                &plan.desired_full,
            );
        }
    }

    pub fn update_live(&self, desired_raw: &str) {
        let desired = desired_raw.trim();
        if desired.is_empty() {
            return;
        }
        let now = Instant::now();
        let plan = {
            let mut g = self.inner.lock();
            if !g.feature_enabled {
                return;
            }
            g.latest_asr = desired.to_string();

            if g.detached_caret_moved {
                return;
            }

            if !Self::resolve_target_locked(&mut g, false) {
                g.pending = Some(desired.to_string());
                return;
            }

            let out_of_caret = if g.win32_out_of_caret {
                g.win32_edit_end_u16
            } else {
                None
            };

            if out_of_caret.is_none() && are_command_modifiers_held() {
                g.pending = Some(desired.to_string());
                return;
            }

            g.pending = None;
            let planned = g.plan_tail_update(desired, MAX_LIVE_BACKSPACES, true, now);
            planned.and_then(|(bs, suffix, new_tail)| {
                let lock = g.target_lock.clone()?;
                Some(PlannedUpdate {
                    lock,
                    epoch: g.seal_epoch,
                    backspaces: bs,
                    suffix,
                    new_tail,
                    desired_full: desired.to_string(),
                    use_win32_out_of_caret: out_of_caret,
                })
            })
        };

        if let Some(p) = plan
            && (p.backspaces > 0 || !p.suffix.is_empty())
        {
            self.execute_planned_update(p);
        }
    }

    pub fn flush_if_modifiers_clear(&self) {
        let now = Instant::now();
        let plan = {
            let mut g = self.inner.lock();
            if !g.feature_enabled || g.detached_caret_moved {
                return;
            }
            let out_of_caret = if g.win32_out_of_caret {
                g.win32_edit_end_u16
            } else {
                None
            };
            if out_of_caret.is_none() && are_command_modifiers_held() {
                return;
            }
            if !Self::resolve_target_locked(&mut g, false) {
                return;
            }
            let Some(pending) = g.pending.take() else {
                return;
            };
            g.plan_tail_update(&pending, MAX_LIVE_BACKSPACES, true, now)
                .and_then(|(bs, suffix, new_tail)| {
                    let lock = g.target_lock.clone()?;
                    Some(PlannedUpdate {
                        lock,
                        epoch: g.seal_epoch,
                        backspaces: bs,
                        suffix,
                        new_tail,
                        desired_full: pending,
                        use_win32_out_of_caret: out_of_caret,
                    })
                })
        };

        if let Some(p) = plan
            && (p.backspaces > 0 || !p.suffix.is_empty())
        {
            self.execute_planned_update(p);
        }
    }

    /// Finalize live typing cleanly once ASR finishes.
    ///
    /// Never injects into a different window/tab, a non-editable element, a moved mid-paragraph
    /// cursor, or while `Ctrl`/`Alt`/`Win` is held. Returns `FinalizeOutcome` so the caller
    /// can keep the pill visible until delivery finishes or safely copy detached text.
    pub fn finalize(
        &self,
        final_text_raw: &str,
        paste_method: PasteMethod,
        restore_clipboard: bool,
        restore_delay_ms: u64,
        on_waiting_modifiers: impl Fn(),
    ) -> FinalizeOutcome {
        let final_text = final_text_raw.trim();
        let (lock, out_of_caret) = {
            let mut g = self.inner.lock();
            if !g.feature_enabled {
                return FinalizeOutcome::NotTyped;
            }
            if g.detached_caret_moved {
                let copy = g.continuation_for_clipboard(final_text);
                return FinalizeOutcome::Detached {
                    text_to_copy: copy,
                    reason: "Continuation copied (cursor moved)",
                };
            }
            if !g.any_typed {
                return FinalizeOutcome::NotTyped;
            }
            let Some(lock) = g.target_lock.clone() else {
                return FinalizeOutcome::NotTyped;
            };
            let verdict = check_focus_lock(&lock, foreground_hwnd(), true, g.strict_control_identity);
            g.last_verdict = verdict;
            if verdict != FocusVerdict::Valid {
                let reason = match verdict {
                    FocusVerdict::DifferentTab => "Copied to clipboard (tab changed)",
                    FocusVerdict::NotEditable => "Copied to clipboard (focus left textbox)",
                    FocusVerdict::DifferentControl => "Copied to clipboard (field changed)",
                    _ => "Copied to clipboard (window changed)",
                };
                return FinalizeOutcome::Detached {
                    text_to_copy: g.continuation_for_clipboard(final_text),
                    reason,
                };
            }
            (
                lock,
                if g.win32_out_of_caret {
                    g.win32_edit_end_u16
                } else {
                    None
                },
            )
        };

        if out_of_caret.is_none()
            && !wait_command_modifiers_release(Duration::from_millis(2000), on_waiting_modifiers)
        {
            let copy = self.inner.lock().continuation_for_clipboard(final_text);
            return FinalizeOutcome::Detached {
                text_to_copy: copy,
                reason: "Copied to clipboard (Ctrl/Alt held)",
            };
        }

        let plan = {
            let mut g = self.inner.lock();
            if g.detached_caret_moved {
                return FinalizeOutcome::Detached {
                    text_to_copy: g.continuation_for_clipboard(final_text),
                    reason: "Continuation copied (cursor moved)",
                };
            }
            let verdict = check_focus_lock(&lock, foreground_hwnd(), true, g.strict_control_identity);
            if verdict != FocusVerdict::Valid {
                return FinalizeOutcome::Detached {
                    text_to_copy: g.continuation_for_clipboard(final_text),
                    reason: "Copied to clipboard (focus changed)",
                };
            }
            let max_bs = if g.user_intervened || !g.anchor_spoken.is_empty() {
                MAX_FINAL_BACKSPACES
            } else {
                MAX_UNANCHORED_FINAL_BACKSPACES
            };
            g.plan_tail_update(final_text, max_bs, false, Instant::now())
                .map(|(bs, suffix, new_tail)| {
                    let bs_u16 = utf16_len_of_last_chars(&g.emitted_tail, bs);
                    (g.seal_epoch, bs, bs_u16, suffix, new_tail)
                })
        };

        let Some((epoch, bs, bs_u16, suffix, new_tail)) = plan else {
            return FinalizeOutcome::Delivered { injected_chars: 0 };
        };
        if bs == 0 && suffix.is_empty() {
            return FinalizeOutcome::Delivered { injected_chars: 0 };
        }

        let char_count = suffix.chars().count();

        // Out-of-caret native Win32 Edit finalization (exact UTF-16 code units!)
        if let Some(end_u16) = out_of_caret {
            let start_u16 = end_u16.saturating_sub(bs_u16.min(end_u16));
            if let Some(new_end) =
                win32_edit_replace_at_offset(lock.focus_hwnd, start_u16, end_u16, &suffix)
            {
                let mut g = self.inner.lock();
                if g.seal_epoch == epoch {
                    g.win32_edit_end_u16 = Some(new_end);
                    g.win32_edit_total_len_u16 = win32_edit_text_len_u16(lock.focus_hwnd);
                    g.record_emitted(final_text, new_tail);
                }
                return FinalizeOutcome::Delivered { injected_chars: 0 };
            }
        }

        // Fast single-paste finalization for large zero-backspace catch-ups on web editors
        // (eliminates 50+ sequential React/Lexical re-renders on sites like Perplexity.ai!).
        // Never use Ctrl+V on terminals (prints `^V`); re-verify focus after modifier wait!
        if bs == 0
            && !lock.is_terminal
            && char_count >= FAST_FINAL_PASTE_CHARS
            && paste_method == PasteMethod::CtrlV
            && restore_clipboard
            && fast_window_and_tab_ok(&lock, foreground_hwnd())
            && !are_command_modifiers_held()
        {
            let focus_guard = || fast_window_and_tab_ok(&lock, foreground_hwnd());
            if paste::deliver_text_exact_checked(
                &suffix,
                PasteMethod::CtrlV,
                true,
                restore_delay_ms,
                Some(&focus_guard),
            )
            .is_ok()
            {
                let mut g = self.inner.lock();
                if g.seal_epoch == epoch {
                    g.record_emitted(final_text, new_tail);
                }
                return FinalizeOutcome::Delivered { injected_chars: 12 };
            }
        }

        let outcome = inject_diff_win32_guarded(bs, &suffix, &lock);
        if outcome.completed {
            let mut g = self.inner.lock();
            if g.seal_epoch == epoch {
                g.record_emitted(final_text, new_tail);
            }
            FinalizeOutcome::Delivered {
                injected_chars: bs + char_count,
            }
        } else {
            let mut g = self.inner.lock();
            if g.seal_epoch == epoch {
                g.record_partial_emitted(
                    outcome.backspaces_sent,
                    &suffix,
                    outcome.chars_sent,
                    final_text,
                );
            }
            FinalizeOutcome::Detached {
                text_to_copy: g.continuation_for_clipboard(final_text),
                reason: "Copied remaining text (interrupted)",
            }
        }
    }

    pub fn undo_on_cancel(&self) {
        let plan = {
            let g = self.inner.lock();
            if !g.feature_enabled || !g.any_typed || g.detached_caret_moved {
                return;
            }
            let Some(ref lock) = g.target_lock else {
                return;
            };
            if check_focus_lock(lock, foreground_hwnd(), false, g.strict_control_identity)
                != FocusVerdict::Valid
                || are_command_modifiers_held()
            {
                return;
            }
            let n = if g.user_intervened || g.anchor_spoken.is_empty() {
                g.emitted_tail.chars().count()
            } else {
                combine_live_text(&g.anchor_spoken, &g.emitted_tail)
                    .chars()
                    .count()
            };
            if n > 0 && n <= MAX_FINAL_BACKSPACES {
                Some((lock.clone(), n))
            } else {
                None
            }
        };

        if let Some((lock, n)) = plan
            && inject_diff_win32_guarded(n, "", &lock).completed
        {
            let mut g = self.inner.lock();
            g.emitted_tail.clear();
            if !g.user_intervened {
                g.anchor_spoken.clear();
                g.typed_asr.clear();
                g.any_typed = false;
            }
        }
    }
}

#[cfg(windows)]
fn is_shell_chrome_hwnd(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    if hwnd == 0 {
        return true;
    }
    let mut buf = [0u16; 96];
    let len = unsafe { GetClassNameW(hwnd as _, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return false;
    }
    let cls = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(
        cls.as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "Progman"
            | "WorkerW"
            | "TaskListThumbnailWnd"
            | "MultitaskingViewFrame"
            | "XamlExplorerHostIslandWindow"
    )
}

#[cfg(not(windows))]
fn is_shell_chrome_hwnd(_hwnd: isize) -> bool {
    false
}

#[cfg(windows)]
pub fn foreground_hwnd() -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize }
}

#[cfg(not(windows))]
pub fn foreground_hwnd() -> isize {
    0
}

#[cfg(windows)]
pub fn are_command_modifiers_held() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    };
    const KEYS: [u16; 4] = [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
    KEYS.iter()
        .any(|&vk| unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 })
}

#[cfg(not(windows))]
pub fn are_command_modifiers_held() -> bool {
    false
}

/// Wait up to `max_wait` for physical `Ctrl`/`Alt`/`Win` to release. Returns `true` when
/// completely clear, or `false` if still held at timeout (caller MUST NOT inject!).
pub fn wait_command_modifiers_release(max_wait: Duration, on_waiting: impl Fn()) -> bool {
    if !are_command_modifiers_held() {
        return true;
    }
    let start = Instant::now();
    let mut notified = false;
    while start.elapsed() < max_wait {
        if !are_command_modifiers_held() {
            return true;
        }
        if !notified && start.elapsed() >= Duration::from_millis(220) {
            notified = true;
            on_waiting();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    !are_command_modifiers_held()
}

struct InjectOutcome {
    backspaces_sent: usize,
    chars_sent: usize,
    completed: bool,
}

/// Micro-chunked, modifier-guarded, focus-guarded Win32 `SendInput` injector.
/// Checks `are_command_modifiers_held()` AND `fast_window_and_tab_ok()` immediately BEFORE
/// every 8-unit batch so holding `Ctrl` or switching tabs mid-stream NEVER fires `Ctrl+D`,
/// `Ctrl+Backspace`, or leaks keystrokes into another tab!
#[cfg(windows)]
fn inject_diff_win32_guarded(
    backspaces: usize,
    suffix: &str,
    lock: &TargetLock,
) -> InjectOutcome {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
        VK_BACK, VK_RETURN,
    };

    if backspaces == 0 && suffix.is_empty() {
        return InjectOutcome {
            backspaces_sent: 0,
            chars_sent: 0,
            completed: true,
        };
    }

    const BATCH_UNITS: usize = 8;
    let mut bs_sent = 0usize;
    let mut chars_sent = 0usize;

    // 1. Send backspaces in guarded micro-batches
    while bs_sent < backspaces {
        if are_command_modifiers_held() || !fast_window_and_tab_ok(lock, foreground_hwnd()) {
            return InjectOutcome {
                backspaces_sent: bs_sent,
                chars_sent: 0,
                completed: false,
            };
        }
        let n = (backspaces - bs_sent).min(BATCH_UNITS);
        let mut inputs = Vec::with_capacity(n * 2);
        for _ in 0..n {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_BACK,
                        wScan: 0,
                        dwFlags: 0,
                        time: 0,
                        dwExtraInfo: MURMUR_EXTRA_INFO,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_BACK,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: MURMUR_EXTRA_INFO,
                    },
                },
            });
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize != inputs.len() {
            return InjectOutcome {
                backspaces_sent: bs_sent + (sent as usize / 2),
                chars_sent: 0,
                completed: false,
            };
        }
        bs_sent += n;
    }

    // 2. Send suffix characters in guarded micro-batches (keeping UTF-16 surrogate pairs atomic!)
    let chars: Vec<char> = suffix.chars().collect();
    while chars_sent < chars.len() {
        if are_command_modifiers_held() || !fast_window_and_tab_ok(lock, foreground_hwnd()) {
            return InjectOutcome {
                backspaces_sent: bs_sent,
                chars_sent,
                completed: false,
            };
        }
        let end = (chars_sent + BATCH_UNITS).min(chars.len());
        let mut inputs = Vec::with_capacity((end - chars_sent) * 4);
        for &ch in &chars[chars_sent..end] {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_RETURN,
                            wScan: 0,
                            dwFlags: 0,
                            time: 0,
                            dwExtraInfo: MURMUR_EXTRA_INFO,
                        },
                    },
                });
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_RETURN,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: MURMUR_EXTRA_INFO,
                        },
                    },
                });
                continue;
            }
            let mut u16_buf = [0u16; 2];
            for &mut unit in ch.encode_utf16(&mut u16_buf) {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: MURMUR_EXTRA_INFO,
                        },
                    },
                });
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: MURMUR_EXTRA_INFO,
                        },
                    },
                });
            }
        }
        if !inputs.is_empty() {
            let sent = unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                )
            };
            if sent as usize != inputs.len() {
                return InjectOutcome {
                    backspaces_sent: bs_sent,
                    chars_sent,
                    completed: false,
                };
            }
        }
        chars_sent = end;
    }

    InjectOutcome {
        backspaces_sent: bs_sent,
        chars_sent,
        completed: true,
    }
}

#[cfg(not(windows))]
fn inject_diff_win32_guarded(
    _backspaces: usize,
    _suffix: &str,
    _lock: &TargetLock,
) -> InjectOutcome {
    InjectOutcome {
        backspaces_sent: 0,
        chars_sent: 0,
        completed: false,
    }
}

/// Compute the exact UTF-16 code-unit length of the trailing `char_count` Unicode scalars of `s`
/// (critical for Win32 `Edit`/`RichEdit` `EM_SETSEL` offsets when text contains emoji!).
fn utf16_len_of_last_chars(s: &str, char_count: usize) -> u32 {
    s.chars()
        .rev()
        .take(char_count)
        .map(|c| c.len_utf16() as u32)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_inner() -> TyperInner {
        TyperInner {
            main_hwnd: 1,
            target_lock: Some(TargetLock {
                hwnd: 2,
                normalized_title: "perplexity - google chrome".into(),
                focus_hwnd: 0,
                is_win32_edit: false,
                is_terminal: false,
                uia: None,
            }),
            feature_enabled: true,
            anchor_spoken: String::new(),
            anchor_needs_space: false,
            emitted_tail: String::new(),
            typed_asr: String::new(),
            latest_asr: String::new(),
            pending: None,
            seal_epoch: 0,
            paused_away: false,
            last_verdict: FocusVerdict::Valid,
            strict_control_identity: false,
            awaiting_post_seal_speech: false,
            detached_caret_moved: false,
            win32_edit_end_u16: None,
            win32_edit_total_len_u16: None,
            win32_out_of_caret: false,
            deferred_churn: None,
            user_intervened: false,
            any_typed: false,
            anchor_miss_streak: 0,
        }
    }

    /// Simulates the EXACT two-phase lock/unlock `LiveTyper::update_live` flow (with `seal_epoch`
    /// check across the SendInput boundary!) so regressions like the v0.3.2 repetition loop are
    /// caught immediately by `cargo test`!
    fn sim_update_two_phase(inner: &mut TyperInner, textbox: &mut String, desired: &str) {
        let epoch = inner.seal_epoch;
        if let Some((bs, suffix, new_tail)) =
            inner.plan_tail_update(desired, MAX_LIVE_BACKSPACES, false, Instant::now())
        {
            for _ in 0..bs {
                textbox.pop();
            }
            textbox.push_str(&suffix);
            if inner.seal_epoch == epoch {
                inner.record_emitted(desired, new_tail);
            }
        }
    }

    #[test]
    fn post_seal_updates_never_repeat_phrase_multiple_times() {
        // Exact regression test for the v0.3.2 4-14x repetition bug!
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update_two_phase(&mut inner, &mut box_text, "split in terms of their");
        assert_eq!(box_text, "split in terms of their");

        // User types a manual character -> seals anchor & sets awaiting_post_seal_speech = true
        box_text.push(' ');
        inner.seal_anchor_at_latest(false);
        assert!(inner.awaiting_post_seal_speech);

        // Subsequent streaming updates MUST record_emitted & advance instead of repeating!
        let steps = [
            "split in terms of their section.",
            "split in terms of their section...",
            "split in terms of their sections.",
            "split in terms of their sections. Oh and I found a glitch.",
        ];
        for s in steps {
            sim_update_two_phase(&mut inner, &mut box_text, s);
        }
        assert!(
            !inner.awaiting_post_seal_speech,
            "awaiting_post_seal_speech must clear once post-seal speech is emitted"
        );
        assert_eq!(
            box_text, "split in terms of their sections. Oh and I found a glitch.",
            "Must NEVER repeat phrases after a manual edit seal! Got: {box_text:?}"
        );
    }

    #[test]
    fn partial_injection_abort_preserves_exact_tail_state() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update_two_phase(&mut inner, &mut box_text, "hello worl");
        assert_eq!(box_text, "hello worl");

        // Suppose user holds Ctrl midway through sending "d today" after only 3 chars ("d t"):
        let desired = "hello world today";
        let (bs, suffix, _) = inner
            .plan_tail_update(desired, MAX_LIVE_BACKSPACES, false, Instant::now())
            .unwrap();
        assert_eq!(bs, 0);
        assert_eq!(suffix, "d today");
        box_text.push_str("d t");
        inner.record_partial_emitted(0, &suffix, 3, desired);
        assert_eq!(inner.emitted_tail, "hello world t");

        // Once Ctrl is released, flushing `pending` sends ONLY "oday" (zero duplication!)
        let pend = inner.pending.take().unwrap();
        sim_update_two_phase(&mut inner, &mut box_text, &pend);
        assert_eq!(box_text, "hello world today");
    }

    #[test]
    fn anti_churn_defers_flickering_tentative_backspaces_but_allows_instant_appends() {
        let mut inner = test_inner();
        let t0 = Instant::now();

        // Pure append fires immediately (0 ms delay!)
        let p1 = inner.plan_tail_update("hello perplexity", MAX_LIVE_BACKSPACES, true, t0);
        assert!(p1.is_some());
        let (_, _, nt) = p1.unwrap();
        inner.record_emitted("hello perplexity", nt);

        // Multi-char backspace flicker immediately after is deferred
        let p2 = inner.plan_tail_update(
            "hello perplexd",
            MAX_LIVE_BACKSPACES,
            true,
            t0 + Duration::from_millis(50),
        );
        assert!(p2.is_none(), "immediate multi-char backspace flicker should defer");

        // Once stable for >= 200 ms, the revision goes through cleanly!
        let p3 = inner.plan_tail_update(
            "hello perplexd",
            MAX_LIVE_BACKSPACES,
            true,
            t0 + Duration::from_millis(280),
        );
        assert!(p3.is_some(), "stabilized revision must commit cleanly");
    }

    #[test]
    fn detached_caret_continuation_extracts_only_untyped_tail() {
        let mut inner = test_inner();
        let mut box_text = String::new();
        sim_update_two_phase(&mut inner, &mut box_text, "First part already typed.");
        inner.detached_caret_moved = true;
        let cont = inner.continuation_for_clipboard(
            "First part already typed. Second part spoken after moving cursor.",
        );
        assert_eq!(cont, "Second part spoken after moving cursor.");
    }

    #[test]
    fn lcp_diff_handles_append_correction_and_arabic() {
        assert_eq!(compute_lcp_diff("", "hello"), (0, "hello"));
        assert_eq!(compute_lcp_diff("hello", "hello world"), (0, " world"));
        assert_eq!(compute_lcp_diff("hello wrold", "hello world"), (4, "orld"));
        assert_eq!(compute_lcp_diff("مرحبا", "مرحبا بك"), (0, " بك"));
        assert_eq!(compute_lcp_diff("same", "same"), (0, ""));
    }

    #[test]
    fn long_sentence_word_one_recapitalization_never_freezes() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        let s1 = "this is a long dictated sentence that keeps going and going across many words without pausing";
        sim_update_two_phase(&mut inner, &mut box_text, s1);
        assert_eq!(box_text, s1);

        let s2 = "This is a long, dictated sentence that keeps going and going across many words without pausing and keeps streaming";
        sim_update_two_phase(&mut inner, &mut box_text, s2);
        assert!(box_text.ends_with("and keeps streaming"));
    }

    #[test]
    fn tabbing_away_buffers_and_resumes_in_original_textbox_without_duplicating() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update_two_phase(&mut inner, &mut box_text, "First sentence here.");
        inner.paused_away = true;
        inner.latest_asr = "First sentence here. Second sentence spoken while away.".into();
        inner.pending = Some(inner.latest_asr.clone());

        let needs_space = !inner.typed_asr.trim().is_empty();
        inner.seal_anchor_on_typed(needs_space);
        inner.paused_away = false;

        let pend = inner.pending.take().unwrap();
        sim_update_two_phase(&mut inner, &mut box_text, &pend);
        assert_eq!(
            box_text,
            "First sentence here. Second sentence spoken while away."
        );
    }

    #[test]
    fn anchor_matching_works_for_arabic_rtl() {
        let anchor = "السلام عليكم ورحمة الله";
        let desired = "السلام عليكم ورحمة الله، كيف حالك اليوم";
        let pos = locate_anchor_end(anchor, desired).expect("Arabic anchor must match");
        let tail = format_tail_slice(&desired[pos..], false);
        assert_eq!(tail, "كيف حالك اليوم");
    }

    #[test]
    fn spoken_delete_across_auto_frozen_anchor_deletes_and_replaces_cleanly() {
        // C2 regression: sentence > 68 chars auto-freezes prefix, then spoken "delete last 2 words"
        // shortens across the auto-frozen boundary and replaces them with "market"!
        let mut inner = test_inner();
        let mut box_text = String::new();
        let long = "Earlier this morning I walked down the street and went straight into the big red store";
        sim_update_two_phase(&mut inner, &mut box_text, long);
        assert_eq!(box_text, long);
        assert!(
            !inner.anchor_spoken.is_empty(),
            "long sentence should have auto-frozen prefix"
        );

        let after_del =
            "Earlier this morning I walked down the street and went straight into the big market";
        sim_update_two_phase(&mut inner, &mut box_text, after_del);
        assert_eq!(box_text, after_del);
    }

    #[test]
    fn post_manual_edit_finalize_delivers_final_spoken_words() {
        // C4 regression: manual edit seals anchor, then user speaks more words right before Stop!
        let mut inner = test_inner();
        let mut box_text = String::new();
        sim_update_two_phase(&mut inner, &mut box_text, "hello world");
        box_text.push(' ');
        inner.seal_anchor_at_latest(false);
        assert!(inner.awaiting_post_seal_speech);
        assert!(inner.emitted_tail.is_empty());

        // Finalize receives "hello world how are you" without any intervening streaming update:
        let plan = inner.plan_tail_update(
            "hello world how are you",
            MAX_FINAL_BACKSPACES,
            false,
            Instant::now(),
        );
        let (bs, suffix, _) = plan.expect("must deliver words spoken right before stop");
        assert_eq!(bs, 0);
        assert_eq!(suffix, "how are you");
    }

    #[test]
    fn utf16_surrogate_backspace_counts_exact_code_units() {
        // H4 regression: emoji is 1 Unicode scalar but 2 UTF-16 code units in Win32 Edit!
        assert_eq!(utf16_len_of_last_chars("hello 🚀", 1), 2);
        assert_eq!(utf16_len_of_last_chars("hello 🚀", 2), 3);
        assert_eq!(utf16_len_of_last_chars("abc", 2), 2);
    }
}
