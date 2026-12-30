use super::{benchmarks, pack_for};
use crate::catalog::{
    ModelFamily, ModelSpec, TINYASR_PACKS, WHISPER_LANGS, find_model, short_model_name,
    supports_language,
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
        _ if spec.family == ModelFamily::TinyAsr => "TinyASR".into(),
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

fn usage(spec: &ModelSpec) -> &'static str {
    if spec.family == ModelFamily::TinyAsr {
        "Live typing with vocabulary hints."
    } else if spec.streaming {
        "Streams text live."
    } else {
        "Transcribes after you stop."
    }
}

type Point = (&'static ModelSpec, u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    Size,
    Speed,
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

// The guide ranks by download size so its relative labels stay useful on any
// machine. Speed still contributes to which models are offered for download
// through `listing`.
fn ranked(points: Vec<Point>, metric: &str, picks: bool) -> Vec<Step> {
    let points = frontier(points, Axis::Size);
    let count = points.len();
    let mut result = Vec::new();
    for (i, (m, error)) in points.into_iter().enumerate() {
        if picks && count > 3 && i != 0 && i != count / 2 && i != count - 1 {
            continue;
        }
        let role = if count == 1 {
            "Recommended"
        } else if i == 0 {
            "Smallest"
        } else if i == count - 1 {
            "Best accuracy"
        } else if picks || i == count / 2 {
            "Balanced"
        } else {
            "Step up"
        };
        let detail = format!("{:.2}% {metric} · {}", f32::from(error) / 100.0, usage(m));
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

pub(super) fn ladder(lang: &str, view: usize) -> (&'static str, Vec<Step>) {
    debug_assert!(view <= BATCH);
    let tiny = pack_for(lang);
    if lang == "en" && view == PICKS {
        return (
            "English top picks · Small test sample. Lower word error rate (WER) is better.",
            vec![
                step(
                    model("tinyasr-en"),
                    "Fastest",
                    "13.86% WER · Live typing with vocabulary hints.",
                ),
                step(
                    model("parakeet-tdt-ctc-110m-q4"),
                    "Balanced",
                    "12.38% WER · Slightly slower than TinyASR, better accuracy.",
                ),
                step(
                    model("canary-180m-flash"),
                    "Best accuracy",
                    "9.90% WER · Slowest of the three, lowest error.",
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
        let mut steps = ranked(points, "WER", false);
        if live {
            if let Some(first) = steps.first_mut() {
                first.role = "Step up";
            }
            steps.insert(
                0,
                step(
                    model("tinyasr-en"),
                    "Fastest",
                    "Live typing with vocabulary hints. No matching LibriSpeech score.",
                ),
            );
        }
        return (
            "GGUF frontier · LibriSpeech test-clean. Lower WER is better.",
            steps,
        );
    }
    if view == STREAM {
        let mut steps = vec![];
        if let Some(pack) = tiny {
            steps.push(step(pack, "Fastest", usage(pack)));
        }
        let nemo = model("nemotron-3.5-asr-streaming-0.6b");
        if supports_language(nemo, lang) {
            steps.push(step(nemo, "Step up", usage(nemo)));
        }
        return (
            if steps.is_empty() {
                "No compatible streaming model here. Choose On stop for batch options."
            } else {
                "Live options by download size. No comparable streaming accuracy scores."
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
        let steps = ranked(points, metric, picks);
        if !steps.is_empty() {
            return (
                "Language frontier · FLEURS family scores. Lower is better. Quantized results may differ.",
                steps,
            );
        }
    }

    let mut specs: Vec<&'static ModelSpec> = Vec::new();
    if picks && let Some(pack) = tiny {
        specs.push(pack);
    }
    for id in [
        "whisper-tiny-q4",
        "whisper-small-q4",
        "whisper-large-v3-turbo-q4",
    ] {
        let m = model(id);
        if supports_language(m, lang) {
            specs.push(m);
        }
    }
    let count = specs.len();
    let steps = specs
        .into_iter()
        .enumerate()
        .map(|(i, m)| {
            let role = if count == 1 {
                "Recommended"
            } else if i == 0 && m.family == ModelFamily::TinyAsr {
                "Fastest"
            } else if i == 0 {
                "Smallest"
            } else if i == count - 1 {
                "Largest"
            } else {
                "Step up"
            };
            let detail = if m.family == ModelFamily::TinyAsr {
                format!("No comparable score · {}", usage(m))
            } else {
                usage(m).to_string()
            };
            step(m, role, detail)
        })
        .collect();
    (
        "Compatible models by size. No comparable accuracy ranking for this language.",
        steps,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ModelFamily, models_in_family};

    fn ids(lang: &str, view: usize) -> Vec<&'static str> {
        ladder(lang, view).1.iter().map(|r| r.spec.id).collect()
    }

    fn assert_no_machine_speed(text: &str) {
        assert!(!text.contains(" ms"), "{text}");
        assert!(!text.contains("×"), "{text}");
        assert!(!text.contains("real time"), "{text}");
    }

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
    fn every_language_and_filter_returns_compatible_models_without_speed_claims() {
        for &(code, _) in &WHISPER_LANGS[1..] {
            for view in [PICKS, STREAM, BATCH] {
                let (explanation, rows) = ladder(code, view);
                assert_no_machine_speed(explanation);
                assert!(view == STREAM || !rows.is_empty(), "{code}");
                for row in rows {
                    assert!(supports_language(row.spec, code), "{code} {}", row.spec.id);
                    assert!(view == PICKS || row.spec.streaming == (view == STREAM));
                    assert_no_machine_speed(&row.detail);
                    assert!(
                        row.detail.contains("WER")
                            || row.detail.contains("CER")
                            || row.detail.contains("Live typing")
                            || row.detail.contains("Streams text")
                            || row.detail.contains("Transcribes after"),
                        "{code} {}: {}",
                        row.spec.id,
                        row.detail
                    );
                }
            }
        }
    }

    #[test]
    fn english_top_picks_use_relative_roles_and_benchmark_wer() {
        let (_, rows) = ladder("en", PICKS);
        assert_eq!(
            rows.iter().map(|r| r.spec.id).collect::<Vec<_>>(),
            [
                "tinyasr-en",
                "parakeet-tdt-ctc-110m-q4",
                "canary-180m-flash"
            ]
        );
        assert_eq!(
            rows.iter().map(|r| r.role).collect::<Vec<_>>(),
            ["Fastest", "Balanced", "Best accuracy"]
        );
        assert!(rows[0].detail.contains("13.86% WER"));
        assert!(rows[1].detail.contains("12.38% WER"));
        assert!(rows[1].detail.contains("Slightly slower"));
        assert!(rows[2].detail.contains("9.90% WER"));
        for row in &rows {
            assert_no_machine_speed(&row.detail);
        }
    }

    #[test]
    fn english_streaming_puts_tinyasr_first_and_steps_up_to_gguf() {
        let (_, rows) = ladder("en", STREAM);
        assert_eq!(
            rows.iter().map(|r| r.spec.id).collect::<Vec<_>>(),
            [
                "tinyasr-en",
                "moonshine-streaming-tiny-q8",
                "moonshine-streaming-small-q8",
                "moonshine-streaming-medium-q8",
                "parakeet-unified-en-0.6b"
            ]
        );
        assert_eq!(
            rows.iter().map(|r| r.role).collect::<Vec<_>>(),
            ["Fastest", "Step up", "Step up", "Balanced", "Best accuracy"]
        );
        assert!(rows[0].detail.contains("No matching LibriSpeech score"));
        for row in &rows {
            assert_no_machine_speed(&row.detail);
        }
    }

    #[test]
    fn english_on_stop_frontier_is_ranked_by_size_with_relative_roles() {
        let (_, rows) = ladder("en", BATCH);
        assert_eq!(
            rows.iter().map(|r| r.spec.id).collect::<Vec<_>>(),
            [
                "whisper-tiny-q4",
                "whisper-base-q4",
                "parakeet-tdt-ctc-110m-q4",
                "canary-180m-flash",
                "cohere-transcribe-2.0-nano",
                "cohere-transcribe-2.0-q4"
            ]
        );
        assert_eq!(rows[0].role, "Smallest");
        assert_eq!(rows.last().unwrap().role, "Best accuracy");
        assert!(rows.iter().any(|r| r.role == "Balanced"));
        for row in &rows {
            assert!(row.detail.contains("% WER · "), "{}", row.detail);
            assert_no_machine_speed(&row.detail);
        }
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
        assert!(ladder("zh", PICKS).1[0].detail.contains("CER"));
        assert!(ids("af", BATCH).contains(&"whisper-small-q4"));
        assert!(ladder("la", PICKS).0.contains("No comparable"));
        assert!(ids("la", STREAM).is_empty());
        assert_eq!(ids("yue", BATCH), ["whisper-large-v3-turbo-q4"]);
        assert_eq!(ladder("yue", BATCH).1[0].role, "Recommended");
        let (_, ar_rows) = ladder("ar", BATCH);
        assert!(ar_rows.iter().all(|r| r.detail.contains("% WER · ")));
        let (_, zh_rows) = ladder("zh", BATCH);
        assert!(zh_rows.iter().all(|r| r.detail.contains("% CER · ")));
    }
}
