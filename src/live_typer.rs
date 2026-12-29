//! Real-time live Unicode textbox streamer for Windows (`SendInput` + `KEYEVENTF_UNICODE`).
//!
//! Engineered for complete edge-case resilience during real-world dictation:
//! - **Tagged Synthetic Input (`MURMUR_EXTRA_INFO`):** Every `SendInput` event carries
//!   our signature so the global input observer distinguishes real physical user keystrokes
//!   and mouse clicks from Murmur's own injected characters.
//! - **Strict Anchor Window Locking (Zero Stray Typing on Tab-Out):** Locks onto the initial
//!   external window where dictation began (`target_hwnd`) and **never** hijacks another
//!   window if you Alt+Tab away to check a reference tab. While away, live typing pauses
//!   safely (zero stray keystrokes or accidental auto-selects in other windows) and buffers
//!   newly spoken words; the instant you switch back to your original window, Murmur
//!   seamlessly continues typing right into your selected textbox!
//! - **Concurrent Manual Editing & Caret Protection (`on_user_manual_edit`):** If you
//!   physically type or click *inside* the active anchor window while dictating, `LiveTyper`
//!   seals cleanly so it **never** backspaces over your manual edits.
//! - **Anchored Sliding-Window Prefix Freezing + Word-Anchored Resync:** Long monologues
//!   never stall or freeze if ASR re-capitalizes word #1 hundreds of characters earlier.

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
/// to ASR re-capitalizing, punctuation edits, OR multi-word shifts across long recordings!
///
/// Crucially, NEVER blindly indexes `d_words[n - 1]` when no word n-gram matches — returning
/// `None` instead guarantees `LiveTyper` never slices into the middle of an unrelated sentence!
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

    // Helper: advance past trailing punctuation attached to the matched anchor word.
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

    // High-confidence consecutive n-gram suffix matching (4 -> 3 -> 2 words) across a wide
    // ±40-word window (with full-utterance fallback for k >= 3!) so long monologues where
    // full-context re-decoding shifts earlier word counts NEVER miss or duplicate sentences!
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

    // Resilient back-off suffix anchor: if full-context re-decode or vocab rescue revised
    // the exact 1..=4 words sitting at the end of `anchor_spoken` (e.g. "same ID as the app"
    // -> "same idea as the application"), anchor on the preceding 3-word / 2-word n-gram and
    // step forward `skip` words so live streaming NEVER freezes mid-paragraph!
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

    // Single-word match (exact or shared >=3-char prefix for morphological revisions like
    // "app" -> "application" or "transcribing" -> "transcribed") within tight ±3 words.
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

    // No high-confidence alignment -> refuse to guess an arbitrary mid-sentence byte offset!
    None
}

/// Proportional boundary fallback used ONLY by the self-healing watchdog when ASR rewrites
/// an entire 5+ word clause across the freeze boundary while speech keeps growing.
fn proportional_anchor_recovery(anchor_spoken: &str, desired: &str) -> Option<usize> {
    let a_words = tokenize_words(anchor_spoken);
    let d_words = tokenize_words(desired);
    if a_words.len() < 3 || d_words.len() <= a_words.len() + 1 {
        return None;
    }
    // Verify the utterance actually shares at least 2 words with our anchor (never fire on unrelated text!)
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
struct TyperInner {
    main_hwnd: isize,
    /// Strictly locked anchor window where dictation began (never hijacked onto tabbed-out windows!).
    target_hwnd: isize,
    feature_enabled: bool,
    /// Spoken prefix that is frozen and MUST NEVER be backspaced over.
    anchor_spoken: String,
    /// Whether the next spoken word immediately after `anchor_spoken` needs a leading space.
    anchor_needs_space: bool,
    /// Short mutable tail currently emitted in `target_hwnd` after `anchor_spoken`.
    emitted_tail: String,
    /// Exact full ASR string already typed into `target_hwnd`.
    typed_asr: String,
    /// Most recent full ASR string received from live streaming (even while paused away!).
    latest_asr: String,
    /// Buffered latest ASR waiting to resume cleanly once focus returns to `target_hwnd`
    /// or modifiers are released.
    pending: Option<String>,
    /// True whenever focus is currently away from `target_hwnd` (another window, Murmur,
    /// or shell chrome). Returning to `target_hwnd` seals on `typed_asr` and flushes `pending`!
    paused_away: bool,
    /// True right after a manual edit inside `target_hwnd` until new speech is emitted,
    /// ensuring `finalize()` never injects pre-edit words on immediate stop.
    awaiting_post_seal_speech: bool,
    user_intervened: bool,
    any_typed: bool,
    anchor_miss_streak: u32,
}

impl TyperInner {
    /// Seal ONLY what has ACTUALLY been typed (`typed_asr`), preserving any un-typed
    /// speech spoken while tabbed away so returning to `target_hwnd` continues seamlessly!
    fn seal_anchor_on_typed(&mut self, needs_space_before_next: bool) {
        if !self.typed_asr.trim().is_empty() {
            self.anchor_spoken = self.typed_asr.trim().to_string();
        } else if !self.emitted_tail.trim().is_empty() {
            self.anchor_spoken = combine_live_text(&self.anchor_spoken, &self.emitted_tail);
        }
        self.emitted_tail.clear();
        self.anchor_needs_space = needs_space_before_next;
        if !self.latest_asr.trim().is_empty() && self.latest_asr.trim() != self.anchor_spoken {
            self.pending = Some(self.latest_asr.clone());
        }
    }

    /// Seal at `latest_asr` when the user manually types or clicks INSIDE `target_hwnd`,
    /// so Murmur NEVER backspaces over manual user edits.
    fn seal_anchor_at_latest(&mut self, needs_space_before_next: bool) {
        if !self.latest_asr.trim().is_empty() {
            self.anchor_spoken = self.latest_asr.trim().to_string();
        } else if !self.typed_asr.trim().is_empty() {
            self.anchor_spoken = self.typed_asr.trim().to_string();
        } else if !self.emitted_tail.trim().is_empty() {
            self.anchor_spoken = combine_live_text(&self.anchor_spoken, &self.emitted_tail);
        }
        self.typed_asr = self.anchor_spoken.clone();
        self.emitted_tail.clear();
        self.pending = None;
        self.anchor_needs_space = needs_space_before_next;
        self.awaiting_post_seal_speech = true;
    }

    fn plan_tail_update(
        &mut self,
        desired: &str,
        max_backspaces: usize,
    ) -> Option<(usize, String, String)> {
        self.latest_asr = desired.to_string();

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
            return None;
        }

        let (backspaces, suffix) = compute_lcp_diff(&self.emitted_tail, &desired_tail);
        if backspaces == 0 && suffix.is_empty() {
            return None;
        }

        if backspaces <= max_backspaces {
            return Some((backspaces, suffix.to_string(), desired_tail));
        }

        // High-confidence word-aligned resync recovery (NEVER blindly indexes by word count!).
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
}

pub struct LiveTyper {
    inner: Mutex<TyperInner>,
}

impl LiveTyper {
    pub fn begin(enabled: bool, main_hwnd: isize) -> Self {
        let fg = foreground_hwnd();
        let target_hwnd = if enabled && fg != 0 && fg != main_hwnd && !is_shell_chrome_hwnd(fg) {
            log::info!("LiveTyper locked onto target HWND 0x{fg:X}");
            fg
        } else {
            if enabled {
                log::info!(
                    "LiveTyper armed (waiting for external textbox focus; fg=0x{fg:X}, main=0x{main_hwnd:X})"
                );
            }
            0
        };
        Self {
            inner: Mutex::new(TyperInner {
                main_hwnd,
                target_hwnd,
                feature_enabled: enabled,
                anchor_spoken: String::new(),
                anchor_needs_space: false,
                emitted_tail: String::new(),
                typed_asr: String::new(),
                latest_asr: String::new(),
                pending: None,
                paused_away: target_hwnd == 0,
                awaiting_post_seal_speech: false,
                user_intervened: false,
                any_typed: false,
                anchor_miss_streak: 0,
            }),
        }
    }

    pub fn target_hwnd(&self) -> isize {
        self.inner.lock().target_hwnd
    }

    pub fn has_typed(&self) -> bool {
        self.inner.lock().any_typed
    }

    pub fn external_window_focused(&self) -> bool {
        let g = self.inner.lock();
        let fg = foreground_hwnd();
        if g.target_hwnd != 0 {
            fg == g.target_hwnd
        } else {
            fg != 0 && fg != g.main_hwnd && !is_shell_chrome_hwnd(fg)
        }
    }

    /// Called by the passive physical input observer on real user keystrokes or mouse clicks!
    ///
    /// - Clicks or keystrokes while tabbed away in ANOTHER window (`paused_away || fg != target_hwnd`)
    ///   are ignored so switching away to browse/read NEVER drops words queued for `target_hwnd`!
    /// - Physical typing or clicks INSIDE the active `target_hwnd` seal at `latest_asr` so
    ///   Murmur NEVER backspaces over manual user edits.
    pub fn on_user_manual_edit(&self, ended_with_whitespace: bool, is_mouse_click: bool) {
        let mut g = self.inner.lock();
        if !g.feature_enabled || g.target_hwnd == 0 || g.paused_away {
            return;
        }
        let fg = foreground_hwnd();
        if fg != g.target_hwnd {
            // Focus is on another window (or a mouse click is switching away/back) ->
            // do NOT drop buffered speech or mess with `target_hwnd`'s anchor!
            return;
        }

        let needs_space = !ended_with_whitespace;
        g.seal_anchor_at_latest(needs_space);
        g.user_intervened = true;
        log::debug!(
            "LiveTyper sealed anchor on manual user {} inside target HWND (needs_space={needs_space}, anchor_chars={})",
            if is_mouse_click { "click" } else { "typing" },
            g.anchor_spoken.chars().count()
        );
    }

    fn resolve_target_locked(g: &mut TyperInner) -> bool {
        let fg = foreground_hwnd();
        if fg == 0 || fg == g.main_hwnd || is_shell_chrome_hwnd(fg) {
            if g.target_hwnd != 0 {
                g.paused_away = true;
            }
            return false;
        }
        if g.target_hwnd == 0 {
            // Dictation was started from Murmur's dashboard; latch once onto the first
            // external window the user focuses and lock strictly to it.
            g.target_hwnd = fg;
            g.paused_away = false;
            log::info!("LiveTyper locked onto first external HWND 0x{fg:X}");
            return true;
        }
        if fg == g.target_hwnd {
            if g.paused_away {
                // Returned to original locked anchor window! Seal strictly on what was ALREADY
                // typed (`typed_asr`) and preserve any continuation words spoken while tabbed
                // away so they stream cleanly right at the existing caret!
                let needs_space = !g.typed_asr.trim().is_empty();
                g.seal_anchor_on_typed(needs_space);
                g.paused_away = false;
                log::info!(
                    "LiveTyper resumed on locked HWND 0x{fg:X} (pending_buffered={})",
                    g.pending.is_some()
                );
            }
            return true;
        }

        // Different external window (`fg != g.target_hwnd`): NEVER hijack focus or spray
        // stray keystrokes into a tabbed-out window! Pause safely and buffer for `target_hwnd`.
        g.paused_away = true;
        false
    }

    pub fn update_live(&self, desired_raw: &str) {
        let desired = desired_raw.trim();
        if desired.is_empty() {
            return;
        }
        let plan = {
            let mut g = self.inner.lock();
            if !g.feature_enabled {
                return;
            }
            g.latest_asr = desired.to_string();

            if !Self::resolve_target_locked(&mut g) {
                g.pending = Some(desired.to_string());
                return;
            }

            if are_command_modifiers_held() {
                g.pending = Some(desired.to_string());
                return;
            }

            g.pending = None;
            let planned = g.plan_tail_update(desired, MAX_LIVE_BACKSPACES);
            planned.map(|(bs, suffix, new_tail)| (g.target_hwnd, bs, suffix, new_tail))
        };

        // Release `self.inner` BEFORE calling Win32 `SendInput` so passive input hooks and
        // window-switch events NEVER contend on this mutex!
        if let Some((target_hwnd, bs, suffix, new_tail)) = plan
            && (bs > 0 || !suffix.is_empty())
            && foreground_hwnd() == target_hwnd
            && inject_diff_win32(bs, &suffix)
        {
            let mut g = self.inner.lock();
            if g.target_hwnd == target_hwnd && !g.awaiting_post_seal_speech {
                g.record_emitted(desired, new_tail);
            }
        }
    }

    pub fn flush_if_modifiers_clear(&self) {
        if are_command_modifiers_held() {
            return;
        }
        let plan = {
            let mut g = self.inner.lock();
            if !g.feature_enabled {
                return;
            }
            if !Self::resolve_target_locked(&mut g) {
                return;
            }
            let Some(pending) = g.pending.take() else {
                return;
            };
            g.plan_tail_update(&pending, MAX_LIVE_BACKSPACES)
                .map(|(bs, suffix, new_tail)| (g.target_hwnd, pending, bs, suffix, new_tail))
        };

        if let Some((target_hwnd, pending, bs, suffix, new_tail)) = plan
            && (bs > 0 || !suffix.is_empty())
            && foreground_hwnd() == target_hwnd
            && inject_diff_win32(bs, &suffix)
        {
            let mut g = self.inner.lock();
            if g.target_hwnd == target_hwnd && !g.awaiting_post_seal_speech {
                g.record_emitted(&pending, new_tail);
            }
        }
    }

    pub fn finalize(&self, final_text_raw: &str) -> bool {
        let final_text = final_text_raw.trim();
        let target = {
            let g = self.inner.lock();
            if !g.feature_enabled || !g.any_typed || g.target_hwnd == 0 {
                return false;
            }
            if foreground_hwnd() != g.target_hwnd {
                return false;
            }
            if g.awaiting_post_seal_speech && g.emitted_tail.is_empty() {
                return true;
            }
            g.target_hwnd
        };

        wait_command_modifiers_release(Duration::from_millis(380));

        let plan = {
            let mut g = self.inner.lock();
            if foreground_hwnd() != target {
                return false;
            }
            if g.awaiting_post_seal_speech && g.emitted_tail.is_empty() {
                return true;
            }
            let max_bs = if g.user_intervened || !g.anchor_spoken.is_empty() {
                MAX_FINAL_BACKSPACES
            } else {
                MAX_UNANCHORED_FINAL_BACKSPACES
            };
            g.plan_tail_update(final_text, max_bs)
        };

        if let Some((bs, suffix, new_tail)) = plan {
            if bs == 0 && suffix.is_empty() {
                return true;
            }
            if foreground_hwnd() == target && inject_diff_win32(bs, &suffix) {
                let mut g = self.inner.lock();
                if g.target_hwnd == target && !g.awaiting_post_seal_speech {
                    g.record_emitted(final_text, new_tail);
                }
                return true;
            }
            return false;
        }
        true
    }

    pub fn undo_on_cancel(&self) {
        let plan = {
            let g = self.inner.lock();
            if !g.feature_enabled || !g.any_typed || g.target_hwnd == 0 {
                return;
            }
            if foreground_hwnd() != g.target_hwnd || are_command_modifiers_held() {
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
                Some((g.target_hwnd, n))
            } else {
                None
            }
        };

        if let Some((target_hwnd, n)) = plan
            && foreground_hwnd() == target_hwnd
            && inject_diff_win32(n, "")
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

/// Filter out Windows desktop/taskbar/tray chrome windows so clicking the taskbar
/// or switching apps via taskbar thumbnails never hijacks `LiveTyper`'s target HWND!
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

fn wait_command_modifiers_release(max_wait: Duration) {
    let start = Instant::now();
    while start.elapsed() < max_wait {
        if !are_command_modifiers_held() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
fn inject_diff_win32(backspaces: usize, suffix: &str) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
        VK_BACK, VK_RETURN,
    };

    let utf16: Vec<u16> = suffix.encode_utf16().collect();
    if backspaces == 0 && utf16.is_empty() {
        return true;
    }

    let mut inputs: Vec<INPUT> = Vec::with_capacity((backspaces + utf16.len()) * 2);

    for _ in 0..backspaces {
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

    for &unit in &utf16 {
        if unit == b'\n' as u16 {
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
        if unit == b'\r' as u16 {
            continue;
        }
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

    let mut ok = true;
    for chunk in inputs.chunks(64) {
        let sent = unsafe {
            SendInput(
                chunk.len() as u32,
                chunk.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize != chunk.len() {
            ok = false;
        }
        if inputs.len() > 64 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    ok
}

#[cfg(not(windows))]
fn inject_diff_win32(_backspaces: usize, _suffix: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_inner() -> TyperInner {
        TyperInner {
            main_hwnd: 1,
            target_hwnd: 2,
            feature_enabled: true,
            anchor_spoken: String::new(),
            anchor_needs_space: false,
            emitted_tail: String::new(),
            typed_asr: String::new(),
            latest_asr: String::new(),
            pending: None,
            paused_away: false,
            awaiting_post_seal_speech: false,
            user_intervened: false,
            any_typed: false,
            anchor_miss_streak: 0,
        }
    }

    fn sim_update(inner: &mut TyperInner, textbox: &mut String, desired: &str) {
        if let Some((bs, suffix, new_tail)) = inner.plan_tail_update(desired, MAX_LIVE_BACKSPACES) {
            for _ in 0..bs {
                textbox.pop();
            }
            textbox.push_str(&suffix);
            inner.record_emitted(desired, new_tail);
        }
    }

    #[test]
    fn lcp_diff_handles_append_correction_and_arabic() {
        assert_eq!(compute_lcp_diff("", "hello"), (0, "hello"));
        assert_eq!(compute_lcp_diff("hello", "hello world"), (0, " world"));
        assert_eq!(compute_lcp_diff("hello wor", "hello world"), (0, "ld"));
        assert_eq!(compute_lcp_diff("hello wrold", "hello world"), (4, "orld"));
        assert_eq!(compute_lcp_diff("مرحبا", "مرحبا بك"), (0, " بك"));
        assert_eq!(compute_lcp_diff("مرحبا بك", "مرحبا بكم"), (0, "م"));
        assert_eq!(compute_lcp_diff("same", "same"), (0, ""));
    }

    #[test]
    fn combine_live_text_handles_punctuation() {
        assert_eq!(combine_live_text("Hello", "world"), "Hello world");
        assert_eq!(combine_live_text("Hello", "."), "Hello.");
        assert_eq!(combine_live_text("", "testing"), "testing");
        assert_eq!(combine_live_text("done", ""), "done");
    }

    #[test]
    fn long_sentence_word_one_recapitalization_never_freezes() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        let s1 = "this is a long dictated sentence that keeps going and going across many words without pausing";
        sim_update(&mut inner, &mut box_text, s1);
        assert_eq!(box_text, s1);

        let s2 = "This is a long, dictated sentence that keeps going and going across many words without pausing and keeps streaming";
        sim_update(&mut inner, &mut box_text, s2);
        assert!(
            box_text.ends_with("and keeps streaming"),
            "Long sentence must keep streaming cleanly instead of freezing: got '{box_text}'"
        );
    }

    #[test]
    fn concurrent_manual_typing_is_never_backspaced() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update(&mut inner, &mut box_text, "I think");
        assert_eq!(box_text, "I think");

        box_text.push_str(" really ");
        inner.seal_anchor_on_typed(false);
        inner.user_intervened = true;

        sim_update(&mut inner, &mut box_text, "I think, it works great");
        assert_eq!(box_text, "I think really it works great");

        sim_update(&mut inner, &mut box_text, "I think, it works great!");
        assert_eq!(box_text, "I think really it works great!");
    }

    #[test]
    fn manual_typing_without_trailing_space_inserts_clean_space() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update(&mut inner, &mut box_text, "hello");
        box_text.push_str(" world");
        inner.seal_anchor_on_typed(true);
        inner.user_intervened = true;

        sim_update(&mut inner, &mut box_text, "hello today");
        assert_eq!(box_text, "hello world today");
    }

    #[test]
    fn tabbing_away_buffers_and_resumes_in_original_textbox_without_duplicating() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        // 1. User speaks first sentence in original locked textbox (HWND 2).
        sim_update(&mut inner, &mut box_text, "First sentence here.");
        assert_eq!(box_text, "First sentence here.");

        // 2. User tabs out to another window -> typing pauses safely and buffers continuation.
        inner.paused_away = true;
        inner.latest_asr = "First sentence here. Second sentence spoken while away.".into();
        inner.pending = Some(inner.latest_asr.clone());

        // 3. Focus returns to original locked HWND 2 -> seals strictly on `typed_asr` and
        //    flushes buffered continuation right at the caret!
        let needs_space = !inner.typed_asr.trim().is_empty();
        inner.seal_anchor_on_typed(needs_space);
        inner.paused_away = false;

        let pend = inner
            .pending
            .take()
            .expect("buffered second sentence must flush when returning to original textbox");
        sim_update(&mut inner, &mut box_text, &pend);
        assert_eq!(
            box_text,
            "First sentence here. Second sentence spoken while away."
        );

        // 4. Further live speech continues cleanly!
        sim_update(
            &mut inner,
            &mut box_text,
            "First sentence here. Second sentence spoken while away. Third sentence too.",
        );
        assert_eq!(
            box_text,
            "First sentence here. Second sentence spoken while away. Third sentence too."
        );
    }

    #[test]
    fn manual_edit_inside_target_seals_without_backspacing_user_text() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update(&mut inner, &mut box_text, "Start of my message.");
        assert_eq!(box_text, "Start of my message.");

        // User manually clicks/types inside target HWND -> seal at latest_asr.
        inner.seal_anchor_at_latest(true);
        assert!(inner.pending.is_none());
        assert!(inner.awaiting_post_seal_speech);

        // Brand-new speech after manual edit streams cleanly and clears flag!
        sim_update(&mut inner, &mut box_text, "Start of my message. Fresh new words.");
        assert!(!inner.awaiting_post_seal_speech);
        assert_eq!(box_text, "Start of my message. Fresh new words.");
    }

    #[test]
    fn large_word_shift_from_second_pass_never_duplicates_or_inserts_mid_sentence() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        // Simulate a long utterance where earlier word counts shift by >10 words when
        // full-context re-decoding runs, while the anchor tail still matches cleanly!
        let initial = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega final anchor phrase";
        sim_update(&mut inner, &mut box_text, initial);
        assert_eq!(box_text, initial);

        let shifted = "alpha beta gamma delta epsilon zeta eta theta iota kappa one two three four five six seven eight nine ten eleven twelve lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega final anchor phrase brand new continuation";
        sim_update(&mut inner, &mut box_text, shifted);
        assert_eq!(
            box_text,
            format!("{initial} brand new continuation"),
            "Word shift >10 words earlier must NEVER duplicate or inject mid-sentence"
        );

        // Completely mismatched text must return None instead of blindly slicing d_words[n-1]!
        assert!(locate_anchor_end("one two three four five", "completely unrelated sentence here").is_none());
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
    fn long_paragraph_boundary_revision_never_stalls_live_typing() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        // Speak enough text to trigger auto-freeze into `anchor_spoken` (>68 chars).
        let p1 = "This is going to be a self hosted service with the same ID as the app and people can save all their transcripts";
        sim_update(&mut inner, &mut box_text, p1);
        assert_eq!(box_text, p1);
        assert!(!inner.anchor_spoken.is_empty());

        // Simulate TinyASR full-context re-decode revising the exact words right at the
        // freeze boundary ("ID as the app" -> "idea as the application") while speaking continues!
        let p2 = "This is going to be a self hosted service with the same idea as the application and people can save all their transcripts plus apply medical vocabularies live";
        sim_update(&mut inner, &mut box_text, p2);
        assert!(
            box_text.ends_with("plus apply medical vocabularies live"),
            "Boundary revision must NOT freeze live streaming! Got: {box_text:?}"
        );
    }
}
