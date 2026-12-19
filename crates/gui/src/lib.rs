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
