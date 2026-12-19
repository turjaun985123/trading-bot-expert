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

// Step 4 modules (100-agent wave, recorded-data walk-forward).
pub mod prop_wf_aggregate;
pub mod prop_wf_costs;
pub mod prop_wf_cross;
pub mod prop_wf_dataset;
pub mod prop_wf_equity;
pub mod prop_wf_grid;
pub mod prop_wf_metrics;
pub mod prop_wf_report;
pub mod prop_wf_sharpe;
pub mod prop_wf_splits;
pub mod wf_breakeven;
pub mod wf_cost_drag;
pub mod wf_cost_model;
pub mod wf_cost_table;
pub mod wf_cross_detect;
pub mod wf_engine;
pub mod wf_equity_mark;
pub mod wf_fee_bps;
pub mod wf_fill_price;
pub mod wf_fold_aggregate;
pub mod wf_fold_calendar;
pub mod wf_fold_plan;
pub mod wf_force_close;
pub mod wf_grid;
pub mod wf_long_only;
pub mod wf_ma_series;
pub mod wf_metric_calmar;
pub mod wf_metric_expectancy;
pub mod wf_metric_exposure;
pub mod wf_metric_maxdd;
pub mod wf_metric_profit_factor;
pub mod wf_metric_return;
pub mod wf_metric_sharpe;
pub mod wf_metric_sortino;
pub mod wf_metric_trades;
pub mod wf_metric_winrate;
pub mod wf_next_open;
pub mod wf_no_lookahead_guard;
pub mod wf_oos_compound;
pub mod wf_overfit_gap;
pub mod wf_param_select;
pub mod wf_position_fsm;
pub mod wf_reentry;
pub mod wf_sensitivity;
pub mod wf_signal_state;
pub mod wf_slippage_bps;
pub mod wf_spread_proxy;
pub mod wf_stability;
pub mod wf_train_test;
pub mod wf_turnover;
pub mod wf_warmup;
