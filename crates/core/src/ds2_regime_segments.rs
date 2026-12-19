//! Segment a close-price series into trend/range regimes.
//!
//! Method (descriptive, not predictive): for each bar, fit a
//! least-squares line to the trailing `window` closes and express its
//! slope in basis points per bar (slope / window mean close * 10,000),
//! so the measure is scale-free. Bars whose slope exceeds a positive
//! threshold are [`Regime::UpTrend`], below the negative threshold
//! [`Regime::DownTrend`], otherwise [`Regime::Range`]. Bars without a
//! full trailing window, or whose window contains a non-finite or
//! non-positive close, are labelled `Range` — unclassified, not a claim
//! the market was ranging. Runs shorter than `min_run` bars are merged
//! into a neighbour so brief slope sign flips do not fragment the
//! series, and the surviving runs are reported as contiguous
//! [`Segment`]s covering the whole input.
//!
//! Limits: this is backward-looking labelling of recorded data. A
//! boundary is only known after the fact, labels lag turning points by
//! roughly half the window, and results are sensitive to the chosen
//! window and threshold. Nothing here implies a regime will persist or
//! that trading on these labels would be profitable.

/// Market regime label assigned to a bar or a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Regime {
    /// Rolling slope above the positive threshold.
    UpTrend,
    /// Rolling slope below the negative threshold.
    DownTrend,
    /// Slope within the threshold band, or not enough data to classify.
    Range,
}

impl Regime {
    /// Short stable name, suitable for reports and CSV output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Regime::UpTrend => "up_trend",
            Regime::DownTrend => "down_trend",
            Regime::Range => "range",
        }
    }
}

/// Parameters controlling regime segmentation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeConfig {
    /// Trailing bars per slope fit. Must be at least 2.
    pub window: usize,
    /// Slope magnitude (bp/bar) a bar must exceed to count as trending.
    /// Must be finite and non-negative.
    pub slope_threshold_bps: f64,
    /// Runs shorter than this are merged into a neighbour. At least 1
    /// (1 disables smoothing).
    pub min_run: usize,
}

impl Default for RegimeConfig {
    /// One day of 15-minute bars (96), 1 bp/bar threshold, runs shorter
    /// than 16 bars (4 hours) smoothed away.
    fn default() -> Self {
        Self {
            window: 96,
            slope_threshold_bps: 1.0,
            min_run: 16,
        }
    }
}

impl RegimeConfig {
    /// Whether the parameters are usable at all.
    pub fn is_valid(&self) -> bool {
        self.window >= 2
            && self.min_run >= 1
            && self.slope_threshold_bps.is_finite()
            && self.slope_threshold_bps >= 0.0
    }
}

/// One maximal run of bars sharing a regime label. `start` is inclusive
/// and `end` exclusive, indexing the segmented close series. Segments
/// from [`segment_regimes`] are contiguous and cover the whole input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Index of the first bar in the segment.
    pub start: usize,
    /// Index one past the last bar in the segment.
    pub end: usize,
    /// Regime label for every bar in the segment.
    pub regime: Regime,
    /// Mean rolling slope over classified bars, bp/bar; `0.0` when no
    /// bar in the segment was classified.
    pub mean_slope_bps_per_bar: f64,
    /// Net change across the segment in bp:
    /// `(close[end - 1] / close[start] - 1) * 10_000`; `0.0` when an
    /// endpoint close is non-finite or non-positive.
    pub net_change_bps: f64,
}

impl Segment {
    /// Number of bars in the segment.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Whether the segment contains no bars.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Fraction of segmented bars in each regime. Sums to 1.0 for a
/// non-empty segmentation; all `0.0` otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeShares {
    /// Fraction of bars labelled [`Regime::UpTrend`].
    pub up_trend: f64,
    /// Fraction of bars labelled [`Regime::DownTrend`].
    pub down_trend: f64,
    /// Fraction of bars labelled [`Regime::Range`].
    pub range: f64,
}

/// Rolling least-squares slope of `closes`, in basis points per bar.
///
/// Same length as `closes`; entry `i` fits `closes[i + 1 - window..=i]`
/// normalised by that window's mean close. `None` for the first
/// `window - 1` bars, windows containing a non-finite or non-positive
/// close, and every bar when `window < 2`. Runs in `O(n * window)`;
/// the default 96-bar window over a year of 15-minute candles is a few
/// million operations.
pub fn rolling_slopes_bps(closes: &[f64], window: usize) -> Vec<Option<f64>> {
    let mut slopes = vec![None; closes.len()];
    if window < 2 || closes.len() < window {
        return slopes;
    }
    let w = window as f64;
    // x coordinates 0..window: mean and centred sum of squares are the
    // same for every window.
    let mean_x = (w - 1.0) / 2.0;
    let sxx: f64 = (0..window).map(|x| (x as f64 - mean_x).powi(2)).sum();
    if sxx <= 0.0 {
        return slopes;
    }
    for (end, slot) in slopes.iter_mut().enumerate().skip(window - 1) {
        let slice = &closes[end + 1 - window..=end];
        if slice.iter().any(|c| !c.is_finite() || *c <= 0.0) {
            continue;
        }
        let mean_y: f64 = slice.iter().sum::<f64>() / w;
        let sxy: f64 = slice
            .iter()
            .enumerate()
            .map(|(x, y)| (x as f64 - mean_x) * (y - mean_y))
            .sum();
        *slot = Some(sxy / sxx / mean_y * 10_000.0);
    }
    slopes
}

/// Classify one slope (bp/bar) against a threshold band. Strictly
/// beyond `+/-threshold_bps` is trending; everything else — including a
/// non-finite slope or threshold — is [`Regime::Range`].
pub fn classify_slope(slope_bps_per_bar: f64, threshold_bps: f64) -> Regime {
    if !slope_bps_per_bar.is_finite() || !threshold_bps.is_finite() || threshold_bps < 0.0 {
        return Regime::Range;
    }
    if slope_bps_per_bar > threshold_bps {
        Regime::UpTrend
    } else if slope_bps_per_bar < -threshold_bps {
        Regime::DownTrend
    } else {
        Regime::Range
    }
}

/// Per-bar regime labels after classification and run smoothing. Same
/// length as `closes`; empty when `config` is invalid. A series shorter
/// than `config.window` is labelled entirely [`Regime::Range`].
pub fn label_series(closes: &[f64], config: &RegimeConfig) -> Vec<Regime> {
    if !config.is_valid() {
        return Vec::new();
    }
    let labels: Vec<Regime> = rolling_slopes_bps(closes, config.window)
        .iter()
        .map(|slope| match slope {
            Some(s) => classify_slope(*s, config.slope_threshold_bps),
            None => Regime::Range,
        })
        .collect();
    smooth_labels(&labels, config.min_run)
}

/// Segment `closes` into contiguous regime runs covering the whole
/// input. Empty when `closes` is empty or `config` is invalid;
/// otherwise ordered, non-overlapping and gap-free.
pub fn segment_regimes(closes: &[f64], config: &RegimeConfig) -> Vec<Segment> {
    if closes.is_empty() || !config.is_valid() {
        return Vec::new();
    }
    let labels = label_series(closes, config);
    let slopes = rolling_slopes_bps(closes, config.window);
    let mut segments = Vec::new();
    let mut start = 0usize;
    for i in 1..=labels.len() {
        if i == labels.len() || labels[i] != labels[start] {
            segments.push(build_segment(closes, &slopes, start, i, labels[start]));
            start = i;
        }
    }
    segments
}

/// Fraction of bars in each regime across `segments`.
pub fn regime_shares(segments: &[Segment]) -> RegimeShares {
    let total: usize = segments.iter().map(|s| s.len()).sum();
    if total == 0 {
        return RegimeShares {
            up_trend: 0.0,
            down_trend: 0.0,
            range: 0.0,
        };
    }
    let bars = |regime: Regime| -> f64 {
        segments
            .iter()
            .filter(|s| s.regime == regime)
            .map(|s| s.len())
            .sum::<usize>() as f64
            / total as f64
    };
    RegimeShares {
        up_trend: bars(Regime::UpTrend),
        down_trend: bars(Regime::DownTrend),
        range: bars(Regime::Range),
    }
}

/// Number of segments carrying `regime`.
pub fn segment_count(segments: &[Segment], regime: Regime) -> usize {
    segments.iter().filter(|s| s.regime == regime).count()
}

/// Merge label runs shorter than `min_run` into a neighbour: the
/// previous run, except a short first run, which joins the next.
/// Repeats until every run is long enough or one run remains.
fn smooth_labels(labels: &[Regime], min_run: usize) -> Vec<Regime> {
    if labels.is_empty() || min_run <= 1 {
        return labels.to_vec();
    }
    // Runs as (regime, start, end); merging only shrinks this list, so
    // the loop terminates.
    let mut runs: Vec<(Regime, usize, usize)> = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        match runs.last_mut() {
            Some((regime, _, end)) if *regime == *label => *end = i + 1,
            _ => runs.push((*label, i, i + 1)),
        }
    }
    loop {
        if runs.len() <= 1 {
            break;
        }
        let Some(idx) = runs.iter().position(|(_, s, e)| e - s < min_run) else {
            break;
        };
        if idx == 0 {
            let (_, start, _) = runs.remove(0);
            runs[0].1 = start;
        } else {
            let (_, _, end) = runs.remove(idx);
            runs[idx - 1].2 = end;
        }
        // A merge can leave equal neighbours; coalesce them.
        let mut merged: Vec<(Regime, usize, usize)> = Vec::with_capacity(runs.len());
        for run in runs {
            match merged.last_mut() {
                Some((regime, _, end)) if *regime == run.0 => *end = run.2,
                _ => merged.push(run),
            }
        }
        runs = merged;
    }
    let mut out = vec![Regime::Range; labels.len()];
    for (regime, start, end) in runs {
        out[start..end].fill(regime);
    }
    out
}

/// Assemble one [`Segment`] with its summary statistics.
fn build_segment(
    closes: &[f64],
    slopes: &[Option<f64>],
    start: usize,
    end: usize,
    regime: Regime,
) -> Segment {
    let classified: Vec<f64> = slopes[start..end].iter().flatten().copied().collect();
    let mean_slope_bps_per_bar = if classified.is_empty() {
        0.0
    } else {
        classified.iter().sum::<f64>() / classified.len() as f64
    };
    let (first, last) = (closes[start], closes[end - 1]);
    let net_change_bps = if first.is_finite() && first > 0.0 && last.is_finite() && last > 0.0 {
        (last / first - 1.0) * 10_000.0
    } else {
        0.0
    };
    Segment {
        start,
        end,
        regime,
        mean_slope_bps_per_bar,
        net_change_bps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64, eps: f64) {
        assert!(
            (actual - expected).abs() < eps,
            "expected {expected}, got {actual}"
        );
    }

    fn linear(start: f64, step: f64, n: usize) -> Vec<f64> {
        (0..n).map(|i| start + step * i as f64).collect()
    }

    // Window 10 leaves 9 unclassified head bars; min_run 16 smooths
    // that head run into the regime that follows.
    fn small_config() -> RegimeConfig {
        RegimeConfig {
            window: 10,
            slope_threshold_bps: 1.0,
            min_run: 16,
        }
    }

    #[test]
    fn rolling_slope_and_classification() {
        let slopes = rolling_slopes_bps(&[100.0, 101.0, 102.0], 3);
        assert_eq!(slopes[0], None);
        assert_eq!(slopes[1], None);
        // Slope 1.0/bar over a mean close of 101.
        approx(slopes[2].expect("classified"), 10_000.0 / 101.0, 1e-9);
        assert_eq!(classify_slope(1.5, 1.0), Regime::UpTrend);
        assert_eq!(classify_slope(-1.5, 1.0), Regime::DownTrend);
        assert_eq!(classify_slope(1.0, 1.0), Regime::Range);
        assert_eq!(classify_slope(-1.0, 1.0), Regime::Range);
        assert_eq!(classify_slope(f64::NAN, 1.0), Regime::Range);
        assert_eq!(classify_slope(5.0, f64::NAN), Regime::Range);
        assert_eq!(Regime::UpTrend.as_str(), "up_trend");
        assert_eq!(Regime::Range.as_str(), "range");
    }

    #[test]
    fn steady_rise_fall_and_flat() {
        let up = segment_regimes(&linear(100.0, 0.5, 200), &small_config());
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].regime, Regime::UpTrend);
        assert_eq!((up[0].start, up[0].end), (0, 200));
        assert!(up[0].mean_slope_bps_per_bar > 1.0);
        assert!(up[0].net_change_bps > 0.0);

        let down = segment_regimes(&linear(200.0, -0.5, 200), &small_config());
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].regime, Regime::DownTrend);
        assert!(down[0].mean_slope_bps_per_bar < -1.0);
        assert!(down[0].net_change_bps < 0.0);

        let flat = segment_regimes(&vec![100.0; 200], &small_config());
        assert_eq!(flat.len(), 1);
        assert_eq!(flat[0].regime, Regime::Range);
        approx(flat[0].mean_slope_bps_per_bar, 0.0, 1e-12);
        approx(flat[0].net_change_bps, 0.0, 1e-12);
    }

    #[test]
    fn segments_are_contiguous_and_cover_input() {
        // Rise, then fall, then flat.
        let mut closes = linear(100.0, 0.5, 150);
        closes.extend(linear(174.5, -0.5, 150));
        closes.extend(vec![100.0; 150]);
        let segments = segment_regimes(&closes, &small_config());
        assert!(segments.len() >= 2);
        assert_eq!(segments.first().expect("non-empty").start, 0);
        assert_eq!(segments.last().expect("non-empty").end, closes.len());
        for pair in segments.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
            assert_ne!(pair[0].regime, pair[1].regime);
            assert!(!pair[0].is_empty());
        }
        assert_eq!(segment_count(&segments, Regime::UpTrend), 1);
        assert_eq!(segment_count(&segments, Regime::DownTrend), 1);
        let shares = regime_shares(&segments);
        approx(
            shares.up_trend + shares.down_trend + shares.range,
            1.0,
            1e-12,
        );
        assert!(shares.up_trend > 0.2 && shares.down_trend > 0.2);
    }

    #[test]
    fn min_run_smoothing_removes_brief_reversal() {
        // Long rise, steep 5-bar drop, rise resumes: with min_run 20
        // the drop must not become its own segment.
        let mut closes = linear(100.0, 0.5, 200);
        let peak = *closes.last().expect("non-empty");
        closes.extend((1..=5).map(|i| peak - i as f64));
        let trough = *closes.last().expect("non-empty");
        closes.extend((1..=200).map(|i| trough + 0.5 * i as f64));
        let config = RegimeConfig {
            min_run: 20,
            ..small_config()
        };
        let segments = segment_regimes(&closes, &config);
        assert_eq!(segment_count(&segments, Regime::DownTrend), 0);
        assert_eq!(segments.last().expect("non-empty").end, closes.len());
    }

    #[test]
    fn short_series_is_single_range_segment() {
        let segments = segment_regimes(&linear(100.0, 1.0, 5), &RegimeConfig::default());
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].regime, Regime::Range);
        assert_eq!(segments[0].len(), 5);
        approx(segments[0].mean_slope_bps_per_bar, 0.0, 1e-12);
        approx(segments[0].net_change_bps, 400.0, 1e-9);
    }

    #[test]
    fn empty_input_and_invalid_config_yield_nothing() {
        assert!(segment_regimes(&[], &RegimeConfig::default()).is_empty());
        assert!(RegimeConfig::default().is_valid());
        let closes = linear(100.0, 0.5, 50);
        for bad in [
            RegimeConfig {
                window: 1,
                ..small_config()
            },
            RegimeConfig {
                slope_threshold_bps: -0.5,
                ..small_config()
            },
            RegimeConfig {
                slope_threshold_bps: f64::INFINITY,
                ..small_config()
            },
            RegimeConfig {
                min_run: 0,
                ..small_config()
            },
        ] {
            assert!(!bad.is_valid());
            assert!(segment_regimes(&closes, &bad).is_empty());
            assert!(label_series(&closes, &bad).is_empty());
        }
        let shares = regime_shares(&[]);
        approx(
            shares.up_trend + shares.down_trend + shares.range,
            0.0,
            1e-12,
        );
    }

    #[test]
    fn non_finite_closes_unclassify_their_windows() {
        let mut closes = linear(100.0, 0.5, 60);
        closes[30] = f64::NAN;
        let slopes = rolling_slopes_bps(&closes, 10);
        // Windows containing index 30 are unclassified; later bars
        // classify again (no NaN poisoning downstream).
        assert!(slopes[30..40].iter().all(|s| s.is_none()));
        assert!(slopes[59].is_some());
        let labels = label_series(&closes, &small_config());
        assert_eq!(labels.len(), closes.len());
        assert_eq!(labels[59], Regime::UpTrend);
    }
}
