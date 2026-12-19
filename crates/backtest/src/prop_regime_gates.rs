//! Property checks for regime gates: a gate may only restrict entries.
//!
//! In Step 5 the RSI mean-reversion strategy is also evaluated with three
//! regime filters (EMA200 slope, ADX14 ranging, ATR14 volatility). Whatever
//! those filters do to returns, one structural invariant must always hold:
//! applying a gate can remove candidate entries but can never create an
//! entry where the underlying strategy did not already signal one.
//!
//! This module models that invariant in isolation, with no dependency on
//! other crate modules. It makes no claim about profitability; a gate that
//! only restricts entries can still make results worse, for example by
//! removing the profitable trades and keeping the losing ones.

/// ADX14 threshold for the ranging-regime gate: entries pass only below it.
pub const ADX_RANGING_MAX: f64 = 25.0;

/// ATR14/close threshold for the volatility gate: entries pass at or below it.
pub const ATR_RATIO_MAX: f64 = 0.004;

/// Lookback, in bars, for the EMA200 slope gate (96 bars of 15m = 24h).
pub const EMA_SLOPE_LOOKBACK_BARS: usize = 96;

/// The three regime gates compared in Step 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegimeGate {
    /// EMA200 now is above EMA200 [`EMA_SLOPE_LOOKBACK_BARS`] bars ago.
    EmaSlopeUp,
    /// ADX14 is below [`ADX_RANGING_MAX`] (ranging, not trending).
    AdxRanging,
    /// ATR14/close is at or below [`ATR_RATIO_MAX`] (calm volatility).
    AtrCalm,
}

/// Per-bar inputs a regime gate may inspect.
///
/// Values are expected to come from closed bars only. Any non-finite value,
/// or a non-positive close, closes every gate: missing or corrupt regime
/// data must restrict entries, never wave them through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegimeInputs {
    /// EMA200 at the signal bar.
    pub ema_now: f64,
    /// EMA200 [`EMA_SLOPE_LOOKBACK_BARS`] bars before the signal bar.
    pub ema_then: f64,
    /// ADX14 at the signal bar.
    pub adx14: f64,
    /// ATR14 at the signal bar.
    pub atr14: f64,
    /// Close price at the signal bar.
    pub close: f64,
}

impl RegimeInputs {
    /// Whether all inputs are usable (finite, with a positive close).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.ema_now.is_finite()
            && self.ema_then.is_finite()
            && self.adx14.is_finite()
            && self.atr14.is_finite()
            && self.close.is_finite()
            && self.close > 0.0
            && self.atr14 >= 0.0
            && self.adx14 >= 0.0
    }
}

/// Whether `gate` permits an entry under `inputs`.
///
/// Invalid inputs close the gate. This function decides permission only; it
/// never generates an entry signal of its own.
#[must_use]
pub fn gate_passes(gate: RegimeGate, inputs: &RegimeInputs) -> bool {
    if !inputs.is_valid() {
        return false;
    }
    match gate {
        RegimeGate::EmaSlopeUp => inputs.ema_now > inputs.ema_then,
        RegimeGate::AdxRanging => inputs.adx14 < ADX_RANGING_MAX,
        RegimeGate::AtrCalm => inputs.atr14 / inputs.close <= ATR_RATIO_MAX,
    }
}

/// Whether every gate in `gates` permits an entry under `inputs`.
///
/// An empty gate list permits everything the strategy signals, which is the
/// ungated baseline. Adding gates can only turn `true` into `false`.
#[must_use]
pub fn all_gates_pass(gates: &[RegimeGate], inputs: &RegimeInputs) -> bool {
    gates.iter().all(|gate| gate_passes(*gate, inputs))
}

/// Apply per-bar gate verdicts to per-bar entry signals.
///
/// The output has one entry per input bar (the shorter length wins if the
/// slices differ) and is `true` only where both the strategy signalled and
/// the gate passed. Hence every gated entry was already an ungated entry:
/// gates restrict, they never add.
#[must_use]
pub fn apply_gate(signals: &[bool], gate_verdicts: &[bool]) -> Vec<bool> {
    signals
        .iter()
        .zip(gate_verdicts.iter())
        .map(|(signal, verdict)| *signal && *verdict)
        .collect()
}

/// Apply a set of regime gates to entry signals over a bar series.
///
/// `inputs` holds one [`RegimeInputs`] per bar, aligned with `signals`.
/// Bars without aligned inputs produce no entry rather than an ungated one,
/// so a length mismatch also only ever restricts.
#[must_use]
pub fn apply_regime_gates(
    signals: &[bool],
    gates: &[RegimeGate],
    inputs: &[RegimeInputs],
) -> Vec<bool> {
    signals
        .iter()
        .zip(inputs.iter())
        .map(|(signal, bar)| *signal && all_gates_pass(gates, bar))
        .collect()
}

/// Number of `true` entries in a signal series.
#[must_use]
pub fn count_entries(signals: &[bool]) -> usize {
    signals.iter().filter(|signal| **signal).count()
}

/// Whether every entry in `subset` is also an entry in `superset`.
///
/// Compared bar by bar over the shorter length; extra trailing entries in
/// `subset` beyond `superset` count as violations, since they would be
/// entries the superset never had.
#[must_use]
pub fn is_entry_subset(subset: &[bool], superset: &[bool]) -> bool {
    if subset.len() > superset.len() && subset[superset.len()..].iter().any(|entry| *entry) {
        return false;
    }
    subset
        .iter()
        .zip(superset.iter())
        .all(|(sub, sup)| !*sub || *sup)
}

/// Check the core invariant for one gated series against its ungated source.
///
/// Returns `true` only if the gated series has no entry the ungated series
/// lacked and its entry count does not exceed the ungated count.
#[must_use]
pub fn gate_only_restricts(ungated: &[bool], gated: &[bool]) -> bool {
    is_entry_subset(gated, ungated) && count_entries(gated) <= count_entries(ungated)
}

#[cfg(test)]
mod tests {
    use super::{
        all_gates_pass, apply_gate, apply_regime_gates, count_entries, gate_only_restricts,
        gate_passes, is_entry_subset, RegimeGate, RegimeInputs, ADX_RANGING_MAX, ATR_RATIO_MAX,
    };

    /// Deterministic LCG so property tests need no external crates.
    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }

        fn next_bool(&mut self) -> bool {
            self.next_u64() % 2 == 0
        }

        /// Uniform value in `[0, 1)`.
        fn next_unit(&mut self) -> f64 {
            (self.next_u64() % 1_000_000) as f64 / 1_000_000.0
        }
    }

    fn random_inputs(rng: &mut Lcg) -> RegimeInputs {
        let close = 50_000.0 + rng.next_unit() * 50_000.0;
        RegimeInputs {
            ema_now: close * (0.95 + rng.next_unit() * 0.1),
            ema_then: close * (0.95 + rng.next_unit() * 0.1),
            adx14: rng.next_unit() * 60.0,
            atr14: close * rng.next_unit() * 0.01,
            close,
        }
    }

    fn random_series(rng: &mut Lcg, bars: usize) -> (Vec<bool>, Vec<RegimeInputs>) {
        let signals = (0..bars).map(|_| rng.next_bool()).collect();
        let inputs = (0..bars).map(|_| random_inputs(rng)).collect();
        (signals, inputs)
    }

    const ALL_GATES: [RegimeGate; 3] = [
        RegimeGate::EmaSlopeUp,
        RegimeGate::AdxRanging,
        RegimeGate::AtrCalm,
    ];

    #[test]
    fn gated_entries_are_always_a_subset_of_ungated() {
        let mut rng = Lcg(0x5eed_0001);
        for _ in 0..200 {
            let (signals, inputs) = random_series(&mut rng, 128);
            for gate in ALL_GATES {
                let gated = apply_regime_gates(&signals, &[gate], &inputs);
                assert!(gate_only_restricts(&signals, &gated));
                assert!(is_entry_subset(&gated, &signals));
                assert!(count_entries(&gated) <= count_entries(&signals));
            }
        }
    }

    #[test]
    fn no_signal_means_no_entry_however_open_the_gate() {
        let mut rng = Lcg(0x5eed_0002);
        let signals = vec![false; 64];
        let inputs: Vec<RegimeInputs> = (0..64).map(|_| random_inputs(&mut rng)).collect();
        for gate in ALL_GATES {
            let gated = apply_regime_gates(&signals, &[gate], &inputs);
            assert_eq!(count_entries(&gated), 0);
        }
        // Even a manually forced-open verdict cannot invent an entry.
        let forced = apply_gate(&signals, &[true; 64]);
        assert_eq!(count_entries(&forced), 0);
    }

    #[test]
    fn stacking_gates_only_restricts_further() {
        let mut rng = Lcg(0x5eed_0003);
        for _ in 0..200 {
            let (signals, inputs) = random_series(&mut rng, 96);
            let ungated = apply_regime_gates(&signals, &[], &inputs);
            assert_eq!(ungated, signals);
            let single = apply_regime_gates(&signals, &[RegimeGate::AdxRanging], &inputs);
            let double = apply_regime_gates(
                &signals,
                &[RegimeGate::AdxRanging, RegimeGate::AtrCalm],
                &inputs,
            );
            let triple = apply_regime_gates(&signals, &ALL_GATES, &inputs);
            assert!(is_entry_subset(&single, &ungated));
            assert!(is_entry_subset(&double, &single));
            assert!(is_entry_subset(&triple, &double));
            assert!(count_entries(&triple) <= count_entries(&double));
            assert!(count_entries(&double) <= count_entries(&single));
        }
    }

    #[test]
    fn applying_a_gate_twice_changes_nothing() {
        let mut rng = Lcg(0x5eed_0004);
        for _ in 0..100 {
            let (signals, inputs) = random_series(&mut rng, 80);
            let verdicts: Vec<bool> = inputs
                .iter()
                .map(|bar| gate_passes(RegimeGate::EmaSlopeUp, bar))
                .collect();
            let once = apply_gate(&signals, &verdicts);
            let twice = apply_gate(&once, &verdicts);
            assert_eq!(once, twice);
            assert!(gate_only_restricts(&signals, &once));
        }
    }

    #[test]
    fn tighter_thresholds_never_admit_more_entries() {
        // Sweep ADX and ATR inputs across their thresholds: once a gate
        // closes as conditions worsen, it must stay closed.
        let base = RegimeInputs {
            ema_now: 101.0,
            ema_then: 100.0,
            adx14: 0.0,
            atr14: 0.0,
            close: 100_000.0,
        };
        let mut adx_open = true;
        for step in 0..=100 {
            let mut bar = base;
            bar.adx14 = f64::from(step);
            let passes = gate_passes(RegimeGate::AdxRanging, &bar);
            if !passes {
                adx_open = false;
            }
            assert!(!passes || adx_open, "ADX gate reopened at step {step}");
        }
        let mut atr_open = true;
        for step in 0..=100 {
            let mut bar = base;
            bar.atr14 = bar.close * f64::from(step) * 0.000_1;
            let passes = gate_passes(RegimeGate::AtrCalm, &bar);
            if !passes {
                atr_open = false;
            }
            assert!(!passes || atr_open, "ATR gate reopened at step {step}");
        }
    }

    #[test]
    fn gate_boundaries_match_the_step5_definitions() {
        let base = RegimeInputs {
            ema_now: 100.0,
            ema_then: 100.0,
            adx14: ADX_RANGING_MAX,
            atr14: 100_000.0 * ATR_RATIO_MAX,
            close: 100_000.0,
        };
        // Flat EMA slope is not "up"; ADX at the cap is not "< 25".
        assert!(!gate_passes(RegimeGate::EmaSlopeUp, &base));
        assert!(!gate_passes(RegimeGate::AdxRanging, &base));
        // ATR ratio at the cap is "<= 0.004", so it passes.
        assert!(gate_passes(RegimeGate::AtrCalm, &base));

        let mut rising = base;
        rising.ema_now = 100.0 + f64::EPSILON;
        assert!(gate_passes(RegimeGate::EmaSlopeUp, &rising));
        let mut calmer = base;
        calmer.adx14 = ADX_RANGING_MAX - f64::EPSILON;
        assert!(gate_passes(RegimeGate::AdxRanging, &calmer));
        let mut all_open = calmer;
        all_open.ema_now = rising.ema_now;
        assert!(all_gates_pass(&ALL_GATES, &all_open));
    }

    #[test]
    fn invalid_inputs_close_every_gate() {
        let good = RegimeInputs {
            ema_now: 101.0,
            ema_then: 100.0,
            adx14: 10.0,
            atr14: 100.0,
            close: 100_000.0,
        };
        assert!(all_gates_pass(&ALL_GATES, &good));
        let broken = [
            RegimeInputs {
                ema_now: f64::NAN,
                ..good
            },
            RegimeInputs {
                adx14: f64::INFINITY,
                ..good
            },
            RegimeInputs {
                atr14: -1.0,
                ..good
            },
            RegimeInputs {
                close: 0.0,
                ..good
            },
            RegimeInputs {
                close: -100_000.0,
                ..good
            },
        ];
        for bar in broken {
            for gate in ALL_GATES {
                assert!(!gate_passes(gate, &bar));
            }
            let gated = apply_regime_gates(&[true], &ALL_GATES, &[bar]);
            assert_eq!(gated, vec![false]);
        }
    }

    #[test]
    fn mismatched_lengths_restrict_rather_than_invent() {
        let signals = [true, true, true];
        let verdicts = [true];
        let gated = apply_gate(&signals, &verdicts);
        assert_eq!(gated, vec![true]);
        assert!(gate_only_restricts(&signals, &gated));

        // A gated series longer than its source, with a trailing entry,
        // is not a subset: that entry came from nowhere.
        assert!(!is_entry_subset(&[true, true], &[true]));
        assert!(is_entry_subset(&[true, false], &[true]));
        assert!(!gate_only_restricts(&[false], &[true]));
    }
}
