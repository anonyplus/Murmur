//! Real-time live Unicode textbox streamer for Windows (`SendInput` + `KEYEVENTF_UNICODE`).
//!
//! Engineered for complete edge-case resilience during real-world dictation:
//! - **Tagged Synthetic Input (`MURMUR_EXTRA_INFO`):** Every `SendInput` event carries
//!   our signature so the global input observer distinguishes real physical user keystrokes
//!   and mouse clicks from Murmur's own injected characters.
//! - **Concurrent Manual Editing & Caret Protection (`on_user_manual_edit`):** If the user
//!   physically types, hits Backspace/Enter, or clicks inside the active textbox while
//!   dictating, `LiveTyper` seals its anchor strictly at `typed_asr` (never wiping un-typed
//!   words spoken while unfocused!) so it **never** backspaces over manual user edits.
//! - **Zero Stale Bursts Across Focus Switches:** Switching to Murmur (or another app)
//!   pauses live typing while keeping the full session recording and History intact. Returning
//!   to your textbox seals strictly at `latest_asr` so sentences spoken while viewing Murmur
//!   are **never** retroactively dumped into the middle of an existing draft — only brand-new
//!   words spoken after returning stream at the caret!
//! - **Shell Chrome Immunity & Smooth Re-Latching:** Taskbar/tray/desktop chrome windows
//!   (`Shell_TrayWnd`, `Progman`, `WorkerW`, etc.) never hijack `target_hwnd`; staying in a
//!   genuinely different external app for `>= 300 ms` seals `latest_asr` and re-latches cleanly.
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
const RELATCH_EXTERNAL_DELAY: Duration = Duration::from_millis(300);
/// Brief OS shell-chrome blips (e.g. a toast notification flashing for <1.2 s) preserve
/// queued text; switching to Murmur itself or another app ALWAYS seals at `latest_asr`
/// so returning never dumps stale sentences into the middle of an existing draft!
const SHELL_CHROME_BLIP_LIMIT: Duration = Duration::from_millis(1200);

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

    // Single-word match allowed ONLY for short anchors (<= 2 words) or within tight ±3 words
    // of expected position so common words ("the", "and") NEVER falsely match mid-sentence!
    let target_last = n - 1;
    let lo = target_last.saturating_sub(3);
    let hi = (target_last + 3).min(d_words.len() - 1);
    let last_norm = &a_words[target_last].norm;
    let mut best1: Option<(usize, usize)> = None;
    for (i, word) in d_words.iter().enumerate().take(hi + 1).skip(lo) {
        if &word.norm == last_norm {
            let dist = i.abs_diff(target_last);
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
    target_hwnd: isize,
    feature_enabled: bool,
    /// Spoken prefix that is frozen and MUST NEVER be backspaced over.
    anchor_spoken: String,
    /// Whether the next spoken word immediately after `anchor_spoken` needs a leading space.
    anchor_needs_space: bool,
    /// Short mutable tail currently emitted in `target_hwnd` after `anchor_spoken`.
    emitted_tail: String,
    /// Exact full ASR string already typed into the textbox (NEVER includes un-typed
    /// words spoken while paused in Murmur!).
    typed_asr: String,
    /// Most recent full ASR string received from live streaming (even while paused!).
    latest_asr: String,
    /// Queued full ASR text waiting strictly for modifier release or brief shell-chrome blip.
    pending: Option<String>,
    /// True whenever focus switched to Murmur (`main_hwnd`) or another app — returning
    /// ALWAYS seals at `latest_asr` so words spoken while viewing the app are never dumped!
    paused_in_app: bool,
    /// Timestamp of a transient Windows shell-chrome focus blip (toast / taskbar hover).
    shell_blip_since: Option<Instant>,
    /// True right after sealing at `latest_asr` until new speech is actually emitted in the
    /// textbox, ensuring `finalize()` never injects trailing away-words on immediate stop!
    awaiting_post_seal_speech: bool,
    /// Tracks a genuinely different external app before re-latching.
    other_fg_since: Option<(isize, Instant)>,
    user_intervened: bool,
    any_typed: bool,
}

impl TyperInner {
    /// Seal ONLY what has ACTUALLY been typed (`typed_asr`), preserving any un-typed
    /// speech queued in `pending` / `latest_asr` (used only for brief OS shell blips).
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

    /// Seal at `latest_asr` and drop stale queued text so resuming after being away in
    /// Murmur or clicking manually only types brand-new words spoken FROM NOW ON
    /// (zero sudden multi-sentence dumps into the middle of an existing draft!).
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
            desired.to_string()
        } else {
            let split_byte = locate_anchor_end(&self.anchor_spoken, desired)?;
            let raw_after = &desired[split_byte..];
            format_tail_slice(raw_after, self.anchor_needs_space)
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
                paused_in_app: target_hwnd == 0,
                shell_blip_since: None,
                awaiting_post_seal_speech: false,
                other_fg_since: None,
                user_intervened: false,
                any_typed: false,
            }),
        }
    }

    pub fn has_typed(&self) -> bool {
        self.inner.lock().any_typed
    }

    pub fn external_window_focused(&self) -> bool {
        let g = self.inner.lock();
        let fg = foreground_hwnd();
        fg != 0 && fg != g.main_hwnd && !is_shell_chrome_hwnd(fg)
    }

    /// Called by the passive physical input observer on real user keystrokes or mouse clicks!
    ///
    /// - If the user clicks back into an external window after viewing Murmur or another app
    ///   (note: `WH_MOUSE_LL` fires ~1 ms BEFORE Windows updates `GetForegroundWindow()`!),
    ///   immediately seal at `latest_asr` so the focus-returning click NEVER dumps stale
    ///   sentences spoken while away into the middle of an existing draft!
    /// - If the user types or clicks inside the active textbox, seal at `latest_asr` so
    ///   Murmur NEVER backspaces over manual edits or injects old words at the new caret!
    pub fn on_user_manual_edit(&self, ended_with_whitespace: bool, is_mouse_click: bool) {
        let mut g = self.inner.lock();
        if !g.feature_enabled {
            return;
        }
        let fg = foreground_hwnd();

        // Catch focus-returning mouse click while Murmur was still briefly foreground
        // (`WH_MOUSE_LL` delivers `WM_LBUTTONDOWN` ~1 ms before `SetForegroundWindow`).
        if is_mouse_click && g.paused_in_app {
            let needs_space = !g.typed_asr.trim().is_empty();
            g.seal_anchor_at_latest(needs_space);
            g.user_intervened = true;
            log::info!("LiveTyper sealed at latest_asr on focus-return click (zero stale dump)");
            return;
        }

        if fg == 0 || fg == g.main_hwnd || is_shell_chrome_hwnd(fg) {
            return;
        }

        let needs_space = !ended_with_whitespace;
        g.seal_anchor_at_latest(needs_space);
        g.user_intervened = true;
        log::info!(
            "LiveTyper sealed anchor on manual user input (needs_space={needs_space}, anchor_chars={})",
            g.anchor_spoken.chars().count()
        );
    }

    fn resolve_target_locked(g: &mut TyperInner, now: Instant) -> bool {
        let fg = foreground_hwnd();
        if fg == 0 || fg == g.main_hwnd {
            // User explicitly focused Murmur (or desktop lost focus) -> pause cleanly
            // and drop pending buffer so returning NEVER dumps speech spoken while in-app!
            g.other_fg_since = None;
            g.shell_blip_since = None;
            g.paused_in_app = true;
            g.pending = None;
            return false;
        }
        if is_shell_chrome_hwnd(fg) {
            g.other_fg_since = None;
            if g.target_hwnd != 0 && g.shell_blip_since.is_none() {
                g.shell_blip_since = Some(now);
            }
            return false;
        }
        if g.target_hwnd == 0 {
            g.target_hwnd = fg;
            g.other_fg_since = None;
            g.shell_blip_since = None;
            g.paused_in_app = false;
            // If user already spoke while Murmur was focused before clicking into an
            // external textbox, seal at `latest_asr` so those in-app sentences are NOT dumped!
            if !g.latest_asr.trim().is_empty() {
                g.seal_anchor_at_latest(false);
                g.user_intervened = true;
            }
            log::info!("LiveTyper late-latched onto external HWND 0x{fg:X}");
            return true;
        }
        if fg == g.target_hwnd {
            if g.paused_in_app {
                log::info!(
                    "LiveTyper resumed on HWND 0x{fg:X} after viewing app -> fresh anchor (zero stale dump)"
                );
                let needs_space = !g.typed_asr.trim().is_empty();
                g.seal_anchor_at_latest(needs_space);
                g.user_intervened = true;
                g.paused_in_app = false;
            } else if let Some(since) = g.shell_blip_since.take() {
                let blip_dur = now.duration_since(since);
                let needs_space = !g.typed_asr.trim().is_empty();
                if blip_dur >= SHELL_CHROME_BLIP_LIMIT {
                    g.seal_anchor_at_latest(needs_space);
                    g.user_intervened = true;
                } else {
                    g.seal_anchor_on_typed(needs_space);
                }
            }
            g.other_fg_since = None;
            return true;
        }

        // Genuinely different external window: wait 300 ms before re-latching cleanly.
        match g.other_fg_since {
            Some((other_hwnd, since)) if other_hwnd == fg => {
                if now.duration_since(since) >= RELATCH_EXTERNAL_DELAY {
                    log::info!(
                        "LiveTyper smoothly re-latched from HWND 0x{:X} -> 0x{fg:X}",
                        g.target_hwnd
                    );
                    g.target_hwnd = fg;
                    g.other_fg_since = None;
                    g.shell_blip_since = None;
                    g.paused_in_app = false;
                    // Fresh external window -> start streaming only brand-new words from now on!
                    g.seal_anchor_at_latest(false);
                    g.user_intervened = true;
                    return true;
                }
                false
            }
            _ => {
                g.other_fg_since = Some((fg, now));
                g.paused_in_app = true;
                g.pending = None;
                false
            }
        }
    }

    pub fn update_live(&self, desired_raw: &str) {
        let desired = desired_raw.trim();
        if desired.is_empty() {
            return;
        }
        let mut g = self.inner.lock();
        if !g.feature_enabled {
            return;
        }
        g.latest_asr = desired.to_string();

        let now = Instant::now();
        if !Self::resolve_target_locked(&mut g, now) {
            // Only queue pending text during brief OS shell-chrome blips, NEVER while paused
            // inside Murmur or another app!
            if !g.paused_in_app {
                g.pending = Some(desired.to_string());
            }
            return;
        }

        if are_command_modifiers_held() {
            g.pending = Some(desired.to_string());
            return;
        }

        g.pending = None;
        Self::apply_locked(&mut g, desired, MAX_LIVE_BACKSPACES);
    }

    pub fn flush_if_modifiers_clear(&self) {
        let mut g = self.inner.lock();
        if !g.feature_enabled {
            return;
        }
        if are_command_modifiers_held() {
            return;
        }
        let now = Instant::now();
        if !Self::resolve_target_locked(&mut g, now) {
            return;
        }
        if let Some(pending) = g.pending.take() {
            Self::apply_locked(&mut g, &pending, MAX_LIVE_BACKSPACES);
        }
    }

    pub fn finalize(&self, final_text_raw: &str) -> bool {
        let final_text = final_text_raw.trim();
        let g = self.inner.lock();
        if !g.feature_enabled || !g.any_typed || g.target_hwnd == 0 {
            return false;
        }
        if foreground_hwnd() != g.target_hwnd {
            return false;
        }
        // If we sealed on manual edit or after returning from Murmur and the user stopped
        // without speaking any brand-new words into the textbox, touch ZERO characters!
        if g.awaiting_post_seal_speech && g.emitted_tail.is_empty() {
            return true;
        }

        let target = g.target_hwnd;
        drop(g);
        wait_command_modifiers_release(Duration::from_millis(380));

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

        if let Some((bs, suffix, new_tail)) = g.plan_tail_update(final_text, max_bs) {
            if bs == 0 && suffix.is_empty() {
                return true;
            }
            if inject_diff_win32(bs, &suffix) {
                g.record_emitted(final_text, new_tail);
                return true;
            }
            return false;
        }
        true
    }

    pub fn undo_on_cancel(&self) {
        let mut g = self.inner.lock();
        if !g.feature_enabled || !g.any_typed || g.target_hwnd == 0 {
            return;
        }
        if foreground_hwnd() != g.target_hwnd || are_command_modifiers_held() {
            return;
        }
        let n = if g.user_intervened {
            g.emitted_tail.chars().count()
        } else {
            
            if g.anchor_spoken.is_empty() {
                g.emitted_tail.chars().count()
            } else {
                combine_live_text(&g.anchor_spoken, &g.emitted_tail)
                    .chars()
                    .count()
            }
        };
        if n > 0 && n <= MAX_FINAL_BACKSPACES
            && inject_diff_win32(n, "") {
                g.emitted_tail.clear();
                if !g.user_intervened {
                    g.anchor_spoken.clear();
                    g.typed_asr.clear();
                    g.any_typed = false;
                }
            }
    }

    fn apply_locked(g: &mut TyperInner, desired: &str, max_backspaces: usize) {
        if let Some((backspaces, suffix, new_tail)) = g.plan_tail_update(desired, max_backspaces) {
            if backspaces == 0 && suffix.is_empty() {
                return;
            }
            if inject_diff_win32(backspaces, &suffix) {
                g.record_emitted(desired, new_tail);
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
            paused_in_app: false,
            shell_blip_since: None,
            awaiting_post_seal_speech: false,
            other_fg_since: None,
            user_intervened: false,
            any_typed: false,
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
    fn returning_from_murmur_flushes_second_sentence_without_duplicating_first() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        // 1. User speaks first sentence in textbox.
        sim_update(&mut inner, &mut box_text, "First sentence here.");
        assert_eq!(box_text, "First sentence here.");

        // 2. Brief Windows shell-chrome blip (<1.2 s, e.g. toast notification) while speaking.
        inner.shell_blip_since = Some(Instant::now());
        inner.latest_asr = "First sentence here. Second sentence spoken while away.".into();
        inner.pending = Some(inner.latest_asr.clone());

        // 3. Focus returns quickly from shell blip -> preserves queued words cleanly!
        let needs_space = !inner.typed_asr.trim().is_empty();
        inner.seal_anchor_on_typed(needs_space);
        inner.shell_blip_since = None;

        let pend = inner
            .pending
            .take()
            .expect("pending second sentence must be preserved on brief shell blip");
        sim_update(&mut inner, &mut box_text, &pend);
        assert_eq!(
            box_text,
            "First sentence here. Second sentence spoken while away."
        );
    }

    #[test]
    fn switching_to_app_never_dumps_stale_sentences_into_existing_draft() {
        let mut inner = test_inner();
        let mut box_text = String::new();

        sim_update(&mut inner, &mut box_text, "Start of my message.");
        assert_eq!(box_text, "Start of my message.");

        // User opens Murmur while speaking (even briefly!) -> paused_in_app drops pending.
        inner.paused_in_app = true;
        inner.latest_asr =
            "Start of my message. Two long sentences spoken while viewing the app.".into();
        inner.pending = None;

        // Returning to textbox seals at `latest_asr` + sets `awaiting_post_seal_speech` ->
        // ZERO stale burst dumped at the click point!
        inner.seal_anchor_at_latest(true);
        inner.paused_in_app = false;
        assert!(inner.pending.is_none());
        assert!(inner.awaiting_post_seal_speech);

        // Brand-new speech after returning streams cleanly and clears `awaiting_post_seal_speech`!
        sim_update(
            &mut inner,
            &mut box_text,
            "Start of my message. Two long sentences spoken while viewing the app. Fresh new words.",
        );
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
}
