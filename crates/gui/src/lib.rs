//! GUI state/model shell.
//!
//! The real egui/eframe window lands in its named GUI step. This shell
//! holds the shared view-model (same core engine as the CLI, no duplicated
//! trading logic) and compiles on every CI platform today.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Dashboard,
    Chart,
    Positions,
    Risk,
    Backtest,
}

#[derive(Debug, Clone, Default)]
pub struct AppState {
    pub screen: Screen,
    pub kill_switch: bool,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_on_dashboard() {
        assert_eq!(AppState::new().screen, Screen::Dashboard);
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod gui_alerts;
pub mod gui_chart_model;
pub mod gui_layout;
pub mod gui_order_form;
pub mod gui_pnl_format;
pub mod gui_positions_model;
pub mod gui_risk_panel;
pub mod gui_settings;
pub mod gui_theme;
pub mod gui_watchlist;
pub mod prop_state;

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod gui_backtest_panel;
pub mod gui_candle_series;
pub mod gui_candle_tooltip;
pub mod gui_chart_scale;
pub mod gui_fetch_status;
pub mod gui_fixture_banner;
pub mod gui_live_banner;
pub mod gui_ma_lines;
pub mod gui_replay_state;
pub mod gui_risk_badge;
pub mod gui_signal_markers;
pub mod prop_chart;

// Step 4 modules (100-agent wave, recorded-data walk-forward).
pub mod gui_wf_dataset_banner;
pub mod gui_wf_drawdown_panel;
pub mod gui_wf_fold_rows;
pub mod gui_wf_fold_selector;
pub mod gui_wf_metrics_cards;
pub mod gui_wf_oos_chart;
pub mod gui_wf_overfit_badge;
pub mod gui_wf_param_heatmap;
pub mod gui_wf_report_export;
pub mod gui_wf_sensitivity_panel;

// Step 5 modules (100-agent wave, RSI reversion + regime filter).
pub mod gui_cmp_dataset_banner5;
pub mod gui_cmp_fold_heatmap;
pub mod gui_cmp_oos_chart;
pub mod gui_cmp_param_stability;
pub mod gui_cmp_pass_badge;
pub mod gui_cmp_regime_badge;
pub mod gui_cmp_report_export;
pub mod gui_cmp_rsi_panel;
pub mod gui_cmp_sensitivity;
pub mod gui_cmp_table;
