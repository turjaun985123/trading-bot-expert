//! Backtest metrics and cost modelling helpers.

/// Net return after a proportional fee, as a fraction (0.01 = 1%).
pub fn net_return(gross: f64, fee_rate: f64) -> f64 {
    gross - fee_rate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_reduces_return() {
        assert!((net_return(0.02, 0.001) - 0.019).abs() < 1e-12);
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod bt_equity_curve;
pub mod bt_expectancy;
pub mod bt_fees;
pub mod bt_max_drawdown;
pub mod bt_profit_factor;
pub mod bt_sharpe;
pub mod bt_slippage;
pub mod bt_trade_stats;
pub mod bt_walk_forward;
pub mod bt_win_rate;
pub mod prop_metrics;

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod bt_claim_guard;
pub mod bt_drawdown_series;
pub mod bt_exposure_time;
pub mod bt_fee_schedule;
pub mod bt_fill_next_open;
pub mod bt_fixture_report;
pub mod bt_metrics_summary;
pub mod bt_no_lookahead;
pub mod bt_position_ledger;
pub mod bt_replay_cursor;
pub mod bt_trade_list;
pub mod prop_replay;
