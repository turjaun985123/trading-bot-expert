//! CLI command model shared by the `trading-bot` binary.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Status,
    Backtest,
    Paper,
    Live,
    Kill,
    Help,
}

pub fn parse_command(arg: Option<&str>) -> Command {
    match arg {
        Some("status") => Command::Status,
        Some("backtest") => Command::Backtest,
        Some("paper") => Command::Paper,
        Some("live") => Command::Live,
        Some("kill") => Command::Kill,
        _ => Command::Help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_commands() {
        assert_eq!(parse_command(Some("paper")), Command::Paper);
        assert_eq!(parse_command(None), Command::Help);
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod cmd_args;
pub mod cmd_config_parse;
pub mod cmd_confirm;
pub mod cmd_exit_codes;
pub mod cmd_help_text;
pub mod cmd_pair_parse;
pub mod cmd_progress;
pub mod cmd_status_format;
pub mod cmd_table_format;
pub mod cmd_timeframe_parse;
pub mod prop_parse;

// Step 3 modules (100-agent wave, BTCUSDT 15m MA crossover).
pub mod cmd_backtest_args;
pub mod cmd_curl_plan;
pub mod cmd_error_hint;
pub mod cmd_fetch_args;
pub mod cmd_fetch_summary;
pub mod cmd_fixture_path;
pub mod cmd_help_step3;
pub mod cmd_live_refusal;
pub mod cmd_ma_params;
pub mod cmd_output_format;
pub mod cmd_replay_args;
pub mod cmd_replay_table;
pub mod prop_step3_args;

// Step 4 modules (100-agent wave, recorded-data walk-forward).
pub mod cmd_dataset_verify_args;
pub mod cmd_wf_args;
pub mod cmd_wf_disclaimer;
pub mod cmd_wf_exit;
pub mod cmd_wf_fold_table;
pub mod cmd_wf_help;
pub mod cmd_wf_report_csv;
pub mod cmd_wf_report_text;
pub mod cmd_wf_sensitivity_args;
pub mod cmd_wf_summary_line;

// Step 5 modules (100-agent wave, RSI reversion + regime filter).
pub mod cmd_cmp_args;
pub mod cmd_cmp_disclaimer;
pub mod cmd_cmp_exit;
pub mod cmd_cmp_fold_rows;
pub mod cmd_cmp_help;
pub mod cmd_cmp_report_csv;
pub mod cmd_cmp_report_text;
pub mod cmd_cost_parse5;
pub mod cmd_dataset_args5;
pub mod cmd_strategy_parse;
