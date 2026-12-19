//! Market-agnostic core types for Trading Bot Expert.
//!
//! Money and prices use a fixed-point [`Decimal`] (scaled by 1e8); floats
//! are only used for indicator math, never for money.

/// Fixed-point decimal, scaled by 10^8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Decimal(pub i128);

impl Decimal {
    pub const SCALE: i128 = 100_000_000;
    pub const ZERO: Decimal = Decimal(0);

    pub fn from_int(v: i64) -> Self {
        Decimal(i128::from(v) * Self::SCALE)
    }

    pub fn to_f64(self) -> f64 {
        self.0 as f64 / Self::SCALE as f64
    }

    pub fn is_positive(self) -> bool {
        self.0 > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candle {
    pub open_time_ms: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
}

impl Candle {
    pub fn is_valid(&self) -> bool {
        self.high >= self.low
            && self.high >= self.open
            && self.high >= self.close
            && self.low <= self.open
            && self.low <= self.close
            && self.volume.0 >= 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Long,
    Short,
    Flat,
}

/// A broker/market adapter. Core logic depends only on this trait so new
/// markets (forex, stocks) can be added as new adapter crates.
pub trait Broker {
    fn name(&self) -> &'static str;
    fn is_testnet(&self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_round_trip() {
        assert!((Decimal::from_int(3).to_f64() - 3.0).abs() < 1e-12);
        assert!(Decimal::from_int(1).is_positive());
        assert!(!Decimal::ZERO.is_positive());
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod cfg_defaults;
pub mod cfg_env_guard;
pub mod cfg_redact;
pub mod cfg_secret_scan;
pub mod cfg_validation;
pub mod data_candle_validation;
pub mod data_order_book;
pub mod data_symbol;
pub mod data_tick;
pub mod data_timeframe;
pub mod ind_atr;
pub mod ind_bollinger;
pub mod ind_ema;
pub mod ind_macd;
pub mod ind_momentum;
pub mod ind_obv;
pub mod ind_rsi;
pub mod ind_sma;
pub mod ind_stochastic;
pub mod ind_vwap;
pub mod prop_candle;
pub mod prop_decimal;
pub mod prop_indicator_bounds;
pub mod prop_signal;
pub mod strat_breakout;
pub mod strat_dca_schedule;
pub mod strat_grid_levels;
pub mod strat_ma_cross;
pub mod strat_rsi_reversion;
pub mod strat_signal_vote;
pub mod strat_take_profit;
pub mod strat_trailing_stop;
pub mod strat_trend_filter;
pub mod strat_volatility_regime;

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod cfg_fixture_label;
pub mod cfg_symbol_allow;
pub mod cfg_testnet_guard;
pub mod data_candle_dedupe;
pub mod data_candle_sort;
pub mod data_close_series;
pub mod data_gap_policy;
pub mod data_price_cents;
pub mod data_resample;
pub mod data_series_stats;
pub mod ind_sma_stream;
pub mod prop_ma_cross;
pub mod prop_series;
pub mod strat_ma_cross_events;
pub mod strat_ma_cross_state;

// Step 4 modules (100-agent wave, recorded-data walk-forward).
pub mod ds_alignment;
pub mod ds_dedupe_merge;
pub mod ds_gap_scan;
pub mod ds_ohlc_sanity;
pub mod ds_period_label;
pub mod ds_price_range;
pub mod ds_recorded_csv;
pub mod ds_sha256;
pub mod ds_source_manifest;
pub mod ds_volume_stats;

// Step 5 modules (100-agent wave, RSI reversion + regime filter).
pub mod ds2_archive_manifest;
pub mod ds2_checksum_verify;
pub mod ds2_drawdown_periods;
pub mod ds2_gap_report;
pub mod ds2_microsecond_ts;
pub mod ds2_monthly_returns;
pub mod ds2_price_normalize;
pub mod ds2_regime_segments;
pub mod ds2_volatility_regime;
pub mod ds2_year_coverage;
