//! Monthly return and regime labelling from candle closes.
//!
//! Groups timestamped closes by UTC calendar month, computes each month's
//! return, and classifies the month as up, down, or range by comparing the
//! return against a caller-supplied threshold. Aggregate statistics over the
//! labelled months are provided for dataset summaries (for example, how many
//! of the recorded months were up versus down).
//!
//! This is descriptive labelling of recorded data only. A month's label says
//! nothing about future returns and is not a trading signal or a claim of
//! profitability.

/// One candle close with its open time in milliseconds since the Unix epoch
/// (UTC), matching the recorded dataset's timestamp convention.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleClose {
    /// Candle open time, milliseconds since the Unix epoch (UTC).
    pub open_time_ms: i64,
    /// Candle close price. Non-finite or non-positive closes are ignored by
    /// [`label_months`].
    pub close: f64,
}

/// Directional classification of a month's return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonthRegime {
    /// Return at or above the positive threshold.
    Up,
    /// Return at or below the negative threshold.
    Down,
    /// Return strictly between the negative and positive thresholds.
    Range,
}

impl MonthRegime {
    /// Stable lowercase name: `"up"`, `"down"`, or `"range"`.
    pub fn as_str(self) -> &'static str {
        match self {
            MonthRegime::Up => "up",
            MonthRegime::Down => "down",
            MonthRegime::Range => "range",
        }
    }
}

/// One labelled calendar month.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonthLabel {
    /// Four-digit year (UTC).
    pub year: i32,
    /// Month of year, 1..=12 (UTC).
    pub month: u32,
    /// Number of valid closes that fell in this month.
    pub bars: usize,
    /// First valid close in the month, in time order.
    pub first_close: f64,
    /// Last valid close in the month, in time order.
    pub last_close: f64,
    /// Month return as a fraction (0.05 means +5%): `last_close / base - 1`,
    /// where `base` is the previous labelled month's `last_close`, or this
    /// month's `first_close` for the first labelled month. Note the first
    /// month therefore measures first-to-last within the month, while later
    /// months measure month-end to month-end.
    pub return_frac: f64,
    /// Classification of `return_frac` against the threshold used.
    pub regime: MonthRegime,
}

/// Aggregate statistics over a set of labelled months.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeStats {
    /// Total labelled months.
    pub months: usize,
    /// Months classified [`MonthRegime::Up`].
    pub up: usize,
    /// Months classified [`MonthRegime::Down`].
    pub down: usize,
    /// Months classified [`MonthRegime::Range`].
    pub range: usize,
    /// Mean of monthly returns; `None` when there are no months.
    pub mean_return_frac: Option<f64>,
    /// Median of monthly returns; `None` when there are no months.
    pub median_return_frac: Option<f64>,
    /// Largest monthly return; `None` when there are no months.
    pub best_return_frac: Option<f64>,
    /// Smallest monthly return; `None` when there are no months.
    pub worst_return_frac: Option<f64>,
    /// Mean return of up months; `None` when there are none.
    pub mean_up_return_frac: Option<f64>,
    /// Mean return of down months; `None` when there are none.
    pub mean_down_return_frac: Option<f64>,
    /// Mean return of range months; `None` when there are none.
    pub mean_range_return_frac: Option<f64>,
}

const MS_PER_DAY: i64 = 86_400_000;

/// UTC `(year, month)` for a millisecond Unix timestamp, month in 1..=12.
///
/// Uses the civil-from-days algorithm; correct for negative timestamps
/// (before 1970) as well.
pub fn month_key_from_ms(open_time_ms: i64) -> (i32, u32) {
    let days = open_time_ms.div_euclid(MS_PER_DAY);
    // Shift epoch to 0000-03-01 so leap days fall at era boundaries.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // day of era, [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // year of era
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year, Mar-based
    let mp = (5 * doy + 2) / 153; // month index, Mar=0 .. Feb=11
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month as u32)
}

/// Classify a monthly return against a symmetric threshold.
///
/// `return_frac >= threshold` is [`MonthRegime::Up`],
/// `return_frac <= -threshold` is [`MonthRegime::Down`], anything between is
/// [`MonthRegime::Range`]. The threshold is taken as an absolute value; a
/// non-finite threshold is treated as zero. A non-finite return classifies
/// as [`MonthRegime::Range`] rather than guessing a direction.
pub fn classify(return_frac: f64, threshold: f64) -> MonthRegime {
    if !return_frac.is_finite() {
        return MonthRegime::Range;
    }
    let t = if threshold.is_finite() {
        threshold.abs()
    } else {
        0.0
    };
    if return_frac >= t && return_frac > 0.0 {
        MonthRegime::Up
    } else if return_frac <= -t && return_frac < 0.0 {
        MonthRegime::Down
    } else {
        MonthRegime::Range
    }
}

/// Label every UTC calendar month present in `candles`.
///
/// Input need not be sorted; valid closes (finite and positive) are sorted
/// by time first. Months with no valid closes produce no label, and gaps in
/// the calendar are not filled: a label's base is the previous *labelled*
/// month's last close even if calendar months are missing between them.
/// Returns labels in chronological order.
pub fn label_months(candles: &[CandleClose], threshold: f64) -> Vec<MonthLabel> {
    let mut valid: Vec<CandleClose> = candles
        .iter()
        .copied()
        .filter(|c| c.close.is_finite() && c.close > 0.0)
        .collect();
    valid.sort_by_key(|c| c.open_time_ms);

    let mut labels: Vec<MonthLabel> = Vec::new();
    for candle in valid {
        let (year, month) = month_key_from_ms(candle.open_time_ms);
        match labels.last_mut() {
            Some(label) if label.year == year && label.month == month => {
                label.bars += 1;
                label.last_close = candle.close;
            }
            _ => labels.push(MonthLabel {
                year,
                month,
                bars: 1,
                first_close: candle.close,
                last_close: candle.close,
                return_frac: 0.0,
                regime: MonthRegime::Range,
            }),
        }
    }

    let mut prev_last: Option<f64> = None;
    for label in &mut labels {
        let base = prev_last.unwrap_or(label.first_close);
        label.return_frac = label.last_close / base - 1.0;
        label.regime = classify(label.return_frac, threshold);
        prev_last = Some(label.last_close);
    }
    labels
}

/// Aggregate statistics over labelled months.
///
/// Counts are exact; means and the median are plain descriptive summaries of
/// the labelled sample, not estimates of any future distribution.
pub fn aggregate(labels: &[MonthLabel]) -> RegimeStats {
    let mut stats = RegimeStats {
        months: labels.len(),
        up: 0,
        down: 0,
        range: 0,
        mean_return_frac: None,
        median_return_frac: None,
        best_return_frac: None,
        worst_return_frac: None,
        mean_up_return_frac: None,
        mean_down_return_frac: None,
        mean_range_return_frac: None,
    };
    if labels.is_empty() {
        return stats;
    }

    let (mut up_sum, mut down_sum, mut range_sum) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut returns: Vec<f64> = Vec::with_capacity(labels.len());
    for label in labels {
        returns.push(label.return_frac);
        match label.regime {
            MonthRegime::Up => {
                stats.up += 1;
                up_sum += label.return_frac;
            }
            MonthRegime::Down => {
                stats.down += 1;
                down_sum += label.return_frac;
            }
            MonthRegime::Range => {
                stats.range += 1;
                range_sum += label.return_frac;
            }
        }
    }

    let total: f64 = returns.iter().sum();
    stats.mean_return_frac = Some(total / labels.len() as f64);
    stats.best_return_frac = returns.iter().copied().reduce(f64::max);
    stats.worst_return_frac = returns.iter().copied().reduce(f64::min);
    stats.mean_up_return_frac = mean_of(up_sum, stats.up);
    stats.mean_down_return_frac = mean_of(down_sum, stats.down);
    stats.mean_range_return_frac = mean_of(range_sum, stats.range);

    returns.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = returns.len() / 2;
    stats.median_return_frac = Some(if returns.len() % 2 == 1 {
        returns[mid]
    } else {
        (returns[mid - 1] + returns[mid]) / 2.0
    });
    stats
}

/// Mean of `sum` over `count`, or `None` when `count` is zero.
fn mean_of(sum: f64, count: usize) -> Option<f64> {
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: i64 = 86_400_000;
    // 2024-01-01T00:00:00Z.
    const JAN_2024: i64 = 1_704_067_200_000;

    fn close_at(open_time_ms: i64, close: f64) -> CandleClose {
        CandleClose {
            open_time_ms,
            close,
        }
    }

    fn assert_approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn month_key_epoch_and_known_dates() {
        assert_eq!(month_key_from_ms(0), (1970, 1));
        assert_eq!(month_key_from_ms(-1), (1969, 12));
        assert_eq!(month_key_from_ms(JAN_2024), (2024, 1));
        // 2024 is a leap year: Jan has 31 days, Feb has 29.
        assert_eq!(month_key_from_ms(JAN_2024 + 31 * DAY_MS), (2024, 2));
        assert_eq!(month_key_from_ms(JAN_2024 + 60 * DAY_MS), (2024, 3));
        assert_eq!(month_key_from_ms(JAN_2024 + 366 * DAY_MS), (2025, 1));
    }

    #[test]
    fn classify_threshold_boundaries() {
        assert_eq!(classify(0.05, 0.03), MonthRegime::Up);
        assert_eq!(classify(0.03, 0.03), MonthRegime::Up);
        assert_eq!(classify(-0.03, 0.03), MonthRegime::Down);
        assert_eq!(classify(-0.10, 0.03), MonthRegime::Down);
        assert_eq!(classify(0.029, 0.03), MonthRegime::Range);
        assert_eq!(classify(0.0, 0.03), MonthRegime::Range);
        assert_eq!(classify(0.0, 0.0), MonthRegime::Range);
        assert_eq!(classify(0.001, 0.0), MonthRegime::Up);
    }

    #[test]
    fn classify_sanitizes_bad_inputs() {
        assert_eq!(classify(f64::NAN, 0.03), MonthRegime::Range);
        assert_eq!(classify(f64::INFINITY, 0.03), MonthRegime::Range);
        // Negative threshold is taken as its absolute value.
        assert_eq!(classify(0.05, -0.03), MonthRegime::Up);
        // Non-finite threshold behaves as zero.
        assert_eq!(classify(-0.001, f64::NAN), MonthRegime::Down);
    }

    #[test]
    fn labels_up_down_and_range_months() {
        let candles = vec![
            // January: 100 -> 110 (first month, first-to-last base).
            close_at(JAN_2024, 100.0),
            close_at(JAN_2024 + 30 * DAY_MS, 110.0),
            // February: ends 99, i.e. -10% versus January's last close.
            close_at(JAN_2024 + 31 * DAY_MS, 105.0),
            close_at(JAN_2024 + 59 * DAY_MS, 99.0),
            // March: ends 100, about +1% versus February: range at 3%.
            close_at(JAN_2024 + 60 * DAY_MS, 98.0),
            close_at(JAN_2024 + 90 * DAY_MS, 100.0),
        ];
        let labels = label_months(&candles, 0.03);
        assert_eq!(labels.len(), 3);

        assert_eq!((labels[0].year, labels[0].month), (2024, 1));
        assert_eq!(labels[0].bars, 2);
        assert_approx(labels[0].return_frac, 0.10);
        assert_eq!(labels[0].regime, MonthRegime::Up);

        assert_eq!((labels[1].year, labels[1].month), (2024, 2));
        assert_approx(labels[1].return_frac, -0.10);
        assert_eq!(labels[1].regime, MonthRegime::Down);

        assert_eq!((labels[2].year, labels[2].month), (2024, 3));
        assert_approx(labels[2].return_frac, 100.0 / 99.0 - 1.0);
        assert_eq!(labels[2].regime, MonthRegime::Range);
    }

    #[test]
    fn unsorted_input_and_invalid_closes() {
        let candles = vec![
            close_at(JAN_2024 + 30 * DAY_MS, 110.0),
            close_at(JAN_2024 + 5 * DAY_MS, f64::NAN),
            close_at(JAN_2024, 100.0),
            close_at(JAN_2024 + 6 * DAY_MS, -1.0),
            close_at(JAN_2024 + 7 * DAY_MS, 0.0),
        ];
        let labels = label_months(&candles, 0.03);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].bars, 2);
        assert_approx(labels[0].first_close, 100.0);
        assert_approx(labels[0].last_close, 110.0);
        assert_eq!(labels[0].regime, MonthRegime::Up);
    }

    #[test]
    fn empty_and_all_invalid_inputs_label_nothing() {
        assert!(label_months(&[], 0.03).is_empty());
        let candles = vec![close_at(JAN_2024, f64::NAN)];
        assert!(label_months(&candles, 0.03).is_empty());
    }

    #[test]
    fn aggregate_counts_and_means() {
        let mk = |month: u32, return_frac: f64, regime: MonthRegime| MonthLabel {
            year: 2024,
            month,
            bars: 1,
            first_close: 100.0,
            last_close: 100.0,
            return_frac,
            regime,
        };
        let labels = vec![
            mk(1, 0.10, MonthRegime::Up),
            mk(2, -0.10, MonthRegime::Down),
            mk(3, 0.01, MonthRegime::Range),
            mk(4, 0.20, MonthRegime::Up),
        ];
        let stats = aggregate(&labels);
        assert_eq!(stats.months, 4);
        assert_eq!((stats.up, stats.down, stats.range), (2, 1, 1));
        assert_approx(stats.mean_return_frac.unwrap(), 0.0525);
        // Sorted returns: -0.10, 0.01, 0.10, 0.20 -> median 0.055.
        assert_approx(stats.median_return_frac.unwrap(), 0.055);
        assert_approx(stats.best_return_frac.unwrap(), 0.20);
        assert_approx(stats.worst_return_frac.unwrap(), -0.10);
        assert_approx(stats.mean_up_return_frac.unwrap(), 0.15);
        assert_approx(stats.mean_down_return_frac.unwrap(), -0.10);
        assert_approx(stats.mean_range_return_frac.unwrap(), 0.01);
    }

    #[test]
    fn aggregate_empty_is_all_none() {
        let stats = aggregate(&[]);
        assert_eq!(stats.months, 0);
        assert_eq!((stats.up, stats.down, stats.range), (0, 0, 0));
        assert!(stats.mean_return_frac.is_none());
        assert!(stats.median_return_frac.is_none());
        assert!(stats.best_return_frac.is_none());
        assert!(stats.mean_up_return_frac.is_none());
    }

    #[test]
    fn regime_names_are_stable() {
        assert_eq!(MonthRegime::Up.as_str(), "up");
        assert_eq!(MonthRegime::Down.as_str(), "down");
        assert_eq!(MonthRegime::Range.as_str(), "range");
    }
}
