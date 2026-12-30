use super::{benchmarks, pack_for};
use crate::catalog::{
    ModelSpec, TINYASR_PACKS, WHISPER_LANGS, find_model, short_model_name, supports_language,
};
use std::collections::HashMap;
use std::sync::OnceLock;

pub(super) const PICKS: usize = 0;
pub(super) const STREAM: usize = 1;
pub(super) const BATCH: usize = 2;

pub(super) struct Step {
    pub spec: &'static ModelSpec,
    pub role: &'static str,
    pub title: String,
    pub detail: String,
}

fn step(spec: &'static ModelSpec, role: &'static str, detail: impl Into<String>) -> Step {
    let title = match spec.id {
        "parakeet-tdt-ctc-110m-q4" => "Parakeet 110M · Q4".into(),
        "canary-180m-flash" => "Canary 180M Flash · Q4".into(),
        _ if spec.family == crate::catalog::ModelFamily::TinyAsr => "TinyASR".into(),
        _ => short_model_name(spec.id),
    };
    Step {
        spec,
        title,
        role,
        detail: detail.into(),
    }
}

fn model(id: &str) -> &'static ModelSpec {
    find_model(id).expect("guide references an existing catalog model")
}

type Point = (&'static ModelSpec, u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    Size,
    Speed,
}

pub(super) fn comparable(lang: &str, view: usize) -> bool {
    (view == BATCH
        && (lang == "en"
            || benchmarks::fleurs(lang)
                .is_some_and(|(_, scores)| scores[1..].iter().any(|&v| v > 0))))
        || (lang == "en" && view == STREAM)
}

// A costlier model must cut error by at least 3% to earn a step. This keeps
// a Q8 that only differs by benchmark noise out of the ladder.
const MIN_GAIN_PERCENT: u32 = 97;

// Exceptions that stay downloadable without winning a measured frontier.
// Keep this list short. Each entry needs a reason a user can act on.
const SPECIALISTS: &[(&str, &str)] = &[(
    "nemotron-3.5-asr-streaming-0.6b",
    "Specialist · live typing in languages without a TinyASR pack",
)];

// Sort by cost, then minimize error at each cost. The publisher reports one
// throughput per family, so equal speed falls back to the smaller download: a
// larger quantization must still cut error by 3% to earn a step. Missing
// scores never enter.
fn frontier(mut points: Vec<Point>, axis: Axis) -> Vec<Point> {
    match axis {
        Axis::Size => points.sort_by_key(|(m, error)| (m.download_bytes, *error)),
        Axis::Speed => {
            points.retain(|(m, _)| benchmarks::speed(m.id).is_some());
            points.sort_by_key(|(m, error)| {
                (
                    std::cmp::Reverse(benchmarks::speed(m.id)),
                    m.download_bytes,
                    *error,
                )
            });
        }
    }
    let mut best = u16::MAX;
    points.retain(|&(_, error)| {
        if error == 0 || u32::from(error) * 100 > u32::from(best) * MIN_GAIN_PERCENT {
            return false;
        }
        best = error;
        true
    });
    points
}

fn fleurs_points(lang: &str, scores: &[u16; 7]) -> Vec<Point> {
    FAMILIES
        .iter()
        .zip(&scores[1..])
        .map(|(id, &score)| (model(id), score))
        .filter(|(m, _)| supports_language(m, lang))
        .collect()
}

/// Why a built-in model is offered for download, or `None` when another
/// listed model is at least as small or fast and more accurate everywhere we
/// have comparable scores. Recomputed from `benchmarks.rs`, so adding a new
/// model's scores there is enough to place it.
pub(crate) fn listing(id: &str) -> Option<&'static str> {
    static LISTED: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    LISTED
        .get_or_init(|| {
            let mut listed = HashMap::new();
            for pack in TINYASR_PACKS {
                listed.insert(pack.id, "Frontier · smallest live model for its languages");
            }
            for &(id, why) in SPECIALISTS {
                listed.insert(id, why);
            }
            for axis in [Axis::Size, Axis::Speed] {
                for live in [false, true] {
                    let points = benchmarks::ENGLISH_GGUF
                        .iter()
                        .map(|&(id, score)| (model(id), score))
                        .filter(|(m, _)| m.streaming == live)
                        .collect();
                    for (m, _) in frontier(points, axis) {
                        listed.entry(m.id).or_insert(if live {
                            "Frontier · English live"
                        } else {
                            "Frontier · English on stop"
                        });
                    }
                }
                for &(code, _) in &WHISPER_LANGS[1..] {
                    if let Some((_, scores)) = benchmarks::fleurs(code) {
                        for (m, _) in frontier(fleurs_points(code, &scores), axis) {
                            listed
                                .entry(m.id)
                                .or_insert("Frontier · multilingual on stop");
                        }
                    }
                }
            }
            listed
        })
        .get(id)
        .copied()
}

fn ranked(points: Vec<Point>, metric: &str, picks: bool, axis: Axis) -> Vec<Step> {
    let points = frontier(points, axis);
    let count = points.len();
    let mut result = Vec::new();
    for (i, (m, error)) in points.into_iter().enumerate() {
        if picks && count > 3 && i != 0 && i != count / 2 && i != count - 1 {
            continue;
        }
        let role = if count == 1 {
            "Recommended"
        } else if i == 0 {
            if axis == Axis::Speed {
                "Fastest"
            } else {
                "Smallest"
            }
        } else if i == count - 1 {
            if axis == Axis::Speed {
                "Best accuracy"
            } else {
                "Lowest error"
            }
        } else if picks || i == count / 2 {
            "Balanced"
        } else {
            "Step up"
        };
        let mut detail = format!("{:.2}% {metric}", f32::from(error) / 100.0);
        if let Some(speed) = benchmarks::speed(m.id) {
            detail.push_str(&format!(
                " · {:.2}× real time on Ryzen 4750U (family reference)",
                f32::from(speed) / 100.0
            ));
            if axis == Axis::Speed && count > 1 && i == count - 1 {
                detail.push_str(" · Slowest in this ladder");
            }
        } else {
            detail.push_str(" · Live typing with vocabulary hints.");
        }
        result.push(step(m, role, detail));
    }
    result
}

const FAMILIES: [&str; 6] = [
    "whisper-tiny-q4",
    "whisper-base-q4",
    "whisper-small-q4",
    "cohere-transcribe-2.0-nano",
    "whisper-large-v3-turbo-q4",
    "cohere-transcribe-2.0-q4",
];

pub(super) fn ladder(lang: &str, view: usize, axis: Axis) -> (&'static str, Vec<Step>) {
    let tiny = pack_for(lang);
    let axis = if comparable(lang, view) {
        axis
    } else {
        Axis::Size
    };
    if lang == "en" && view == PICKS {
        return (
            "English laptop frontier · Three picks from small T480 tests. Wait and word error were measured separately.",
            vec![
                step(
                    model("tinyasr-en"),
                    "Fastest response",
                    "439 ms · 13.86% WER. Live typing with vocabulary hints.",
                ),
                step(
                    model("parakeet-tdt-ctc-110m-q4"),
                    "Balanced",
                    "490 ms · 12.38% WER. Fastest batch option tested.",
                ),
                step(
                    model("canary-180m-flash"),
                    "Best accuracy",
                    "785 ms · 9.90% WER. Lowest error and longest wait of these three.",
                ),
            ],
        );
    }
    if lang == "en" {
        let live = view == STREAM;
        let points = benchmarks::ENGLISH_GGUF
            .iter()
            .map(|&(id, score)| (model(id), score))
            .filter(|(m, _)| m.streaming == live && supports_language(m, lang))
            .collect();
        let mut steps = ranked(points, "WER", false, axis);
        if live {
            steps.insert(
                0,
                step(
                    model("tinyasr-en"),
                    "Start here",
                    "Lightweight live typing. No matching LibriSpeech score.",
                ),
            );
        }
        return (
            "GGUF frontier · LibriSpeech test-clean. Offline reference scores, lower is better.",
            steps,
        );
    }
    if view == STREAM {
        let mut steps = vec![];
        if let Some(pack) = tiny {
            steps.push(step(
                pack,
                "Lightweight",
                "Live typing with vocabulary hints. Start here on a laptop.",
            ));
        }
        let nemo = model("nemotron-3.5-asr-streaming-0.6b");
        if supports_language(nemo, lang) {
            steps.push(step(
                nemo,
                "Multilingual",
                "Larger streaming model. Select Fixed for this language.",
            ));
        }
        return (
            if steps.is_empty() {
                "No compatible streaming model here. Choose On stop for batch options."
            } else {
                "Live options by download size. No directly comparable streaming accuracy scores."
            },
            steps,
        );
    }

    let picks = view == PICKS;
    if let Some((metric, scores)) = benchmarks::fleurs(lang) {
        let mut points = fleurs_points(lang, &scores);
        if picks && let Some(pack) = tiny {
            points.push((pack, scores[0]));
        }
        let steps = ranked(points, metric, picks, axis);
        if !steps.is_empty() {
            return (
                "Language frontier · FLEURS family scores, lower is better. Quantized results may differ.",
                steps,
            );
        }
    }

    let mut steps = Vec::new();
    if picks && let Some(pack) = tiny {
        steps.push(step(pack, "Live", "Types as you speak."));
    }
    for (id, role) in [
        ("whisper-tiny-q4", "Smallest batch"),
        ("whisper-small-q4", "Mid-size"),
        ("whisper-large-v3-turbo-q4", "Large"),
    ] {
        let m = model(id);
        if supports_language(m, lang) {
            steps.push(step(m, role, "Transcribes the recording after release."));
        }
    }
    (
        "Compatible models by size. No comparable accuracy ranking for this language.",
        steps,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ModelFamily, models_in_family};

    #[test]
    fn downloads_keep_frontier_models_and_named_specialists_only() {
        for id in [
            "tinyasr-ar",
            "tinyasr-hu-fi-et",
            "whisper-tiny-q4",
            "whisper-small-q4",
            "whisper-large-v3-turbo-q4",
            "parakeet-tdt-ctc-110m-q4",
            "canary-180m-flash",
            "cohere-transcribe-2.0-nano",
            "cohere-transcribe-2.0-q4",
            "moonshine-streaming-tiny-q8",
            "parakeet-unified-en-0.6b",
            "nemotron-3.5-asr-streaming-0.6b",
        ] {
            assert!(listing(id).is_some(), "{id}");
        }
        for id in [
            "parakeet-unified-en-0.6b-q8",
            "cohere-transcribe-2.0-nano-q8",
            "canary-180m-flash-q8",
            "canary-1b-v2-q4",
            "whisper-medium-q4",
            "whisper-large-v3-turbo-q8",
            "nemotron-speech-en-0.6b-q4",
            "cohere-transcribe-arabic-q4",
        ] {
            assert!(listing(id).is_none(), "{id}");
        }
        for &family in ModelFamily::GGUF_FAMILIES {
            assert!(
                models_in_family(family)
                    .iter()
                    .any(|m| listing(m.id).is_some())
            );
        }
        for (id, _) in SPECIALISTS {
            assert!(find_model(id).is_some(), "{id}");
        }
    }

    #[test]
    fn frontier_drops_dominated_missing_and_equally_accurate_larger_models() {
        let small = model("whisper-tiny-q4");
        let big = model("whisper-small-q4");
        let middle = model("whisper-base-q4");
        let points = frontier(
            vec![
                (big, 42),
                (middle, 42),
                (small, 100),
                (small, 0),
                (small, 110),
            ],
            Axis::Size,
        );
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].1, 100);
        assert_eq!(points[1].0.id, middle.id);
    }

    #[test]
    fn every_language_and_filter_returns_compatible_models() {
        for &(code, _) in &WHISPER_LANGS[1..] {
            for (view, axis) in [
                (PICKS, Axis::Size),
                (STREAM, Axis::Size),
                (BATCH, Axis::Size),
                (STREAM, Axis::Speed),
                (BATCH, Axis::Speed),
            ] {
                let (_, rows) = ladder(code, view, axis);
                assert!(view == STREAM || !rows.is_empty(), "{code}");
                for row in rows {
                    assert!(supports_language(row.spec, code), "{code} {}", row.spec.id);
                    assert!(view == PICKS || row.spec.streaming == (view == STREAM));
                }
            }
        }
    }

    #[test]
    fn speed_and_size_answer_different_questions() {
        let (_, rows) = ladder("en", BATCH, Axis::Speed);
        assert_eq!(rows[0].spec.id, "parakeet-tdt-ctc-110m-q4");
        assert_eq!(rows[0].role, "Fastest");
        assert_eq!(rows.last().unwrap().spec.id, "cohere-transcribe-2.0-q4");
        assert_eq!(ids("en", BATCH)[0], "whisper-tiny-q4");
        for pair in rows.windows(2) {
            assert!(benchmarks::speed(pair[0].spec.id) > benchmarks::speed(pair[1].spec.id));
        }
    }

    fn ids(lang: &str, view: usize) -> Vec<&'static str> {
        ladder(lang, view, Axis::Size)
            .1
            .iter()
            .map(|r| r.spec.id)
            .collect()
    }

    #[test]
    fn english_picks_and_gguf_frontiers_stay_distinct() {
        assert_eq!(
            ids("en", PICKS),
            [
                "tinyasr-en",
                "parakeet-tdt-ctc-110m-q4",
                "canary-180m-flash"
            ]
        );
        assert_eq!(
            ids("en", BATCH),
            [
                "whisper-tiny-q4",
                "whisper-base-q4",
                "parakeet-tdt-ctc-110m-q4",
                "canary-180m-flash",
                "cohere-transcribe-2.0-nano",
                "cohere-transcribe-2.0-q4"
            ]
        );
        assert!(ids("en", STREAM).contains(&"parakeet-unified-en-0.6b"));
    }

    #[test]
    fn language_scores_and_missing_data_drive_different_recommendations() {
        assert_eq!(
            ids("ar", PICKS),
            [
                "tinyasr-ar",
                "cohere-transcribe-2.0-nano",
                "cohere-transcribe-2.0-q4"
            ]
        );
        assert_eq!(ids("fa", PICKS), ["tinyasr-fa"]);
        assert!(ladder("zh", PICKS, Axis::Size).1[0].detail.contains("CER"));
        assert!(ids("af", BATCH).contains(&"whisper-small-q4"));
        assert!(ladder("la", PICKS, Axis::Size).0.contains("No comparable"));
        assert!(ids("la", STREAM).is_empty());
        assert_eq!(ids("yue", BATCH), ["whisper-large-v3-turbo-q4"]);
    }
}
