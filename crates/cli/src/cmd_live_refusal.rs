//! Live-trading refusal for the Trading Bot Expert CLI (Step 3).
//!
//! Step 3 is testnet-only: BTCUSDT on the 15m timeframe with an MA
//! crossover (fast 9 / slow 21) strategy, Binance Spot testnet data,
//! no API keys, and no orders of any kind. Anything that asks for
//! live trading, a live/mainnet environment, order placement, real
//! money, or credentials is refused before any other work happens.
//!
//! This module is pure logic: it classifies an argument list, builds
//! the refusal message, and maps the refusal to a process exit code.
//! It performs no network or file I/O and never echoes a secret value
//! back to the user. Classification is fail-closed: an explicit
//! `--live` anywhere in the arguments refuses the whole invocation,
//! even if `--testnet` or `--dry-run` is also present, and argument
//! order never changes the verdict. Explicitly disabling live mode
//! (`--live=false`, `--no-live`, `--env=testnet`) is not a refusal.

use std::fmt;

/// Process exit code for every live-trading refusal.
///
/// This is `EX_NOPERM` (77) from `sysexits.h`: the request was
/// understood, but this build is not permitted to perform it. It is
/// deliberately distinct from a usage error (2), so scripts can tell
/// "you typed something wrong" apart from "live trading is refused".
pub const EXIT_LIVE_REFUSED: i32 = 77;

/// Process exit code for a successful invocation (for contrast).
pub const EXIT_SUCCESS: i32 = 0;

/// Process exit code for an invalid command line (for contrast).
pub const EXIT_USAGE_ERROR: i32 = 2;

/// The only market Step 3 supports.
pub const SUPPORTED_SYMBOL: &str = "BTCUSDT";

/// The only timeframe Step 3 supports.
pub const SUPPORTED_TIMEFRAME: &str = "15m";

/// Maximum length of a trigger token echoed in a refusal message.
pub const MAX_TRIGGER_LEN: usize = 48;

/// Why an invocation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefusalReason {
    /// An explicit live flag or live subcommand was given.
    ExplicitLive,
    /// The environment/mode/network was set to a live value.
    LiveEnvironment,
    /// An endpoint that is not the testnet endpoint was given.
    LiveEndpoint,
    /// Order placement was requested; Step 3 places no orders.
    OrderPlacement,
    /// Real-money trading was requested.
    RealMoney,
    /// API credentials were supplied; Step 3 accepts no API keys.
    CredentialsNotAccepted,
}

impl RefusalReason {
    /// Every refusal reason, in declaration order.
    pub fn all() -> [Self; 6] {
        [
            Self::ExplicitLive,
            Self::LiveEnvironment,
            Self::LiveEndpoint,
            Self::OrderPlacement,
            Self::RealMoney,
            Self::CredentialsNotAccepted,
        ]
    }

    /// Short stable machine-readable name, e.g. for logs or JSON.
    pub fn name(self) -> &'static str {
        match self {
            Self::ExplicitLive => "explicit_live",
            Self::LiveEnvironment => "live_environment",
            Self::LiveEndpoint => "live_endpoint",
            Self::OrderPlacement => "order_placement",
            Self::RealMoney => "real_money",
            Self::CredentialsNotAccepted => "credentials_not_accepted",
        }
    }

    /// One-sentence human explanation of this reason.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::ExplicitLive => "live trading was requested explicitly",
            Self::LiveEnvironment => "a live/mainnet environment was selected",
            Self::LiveEndpoint => "a non-testnet endpoint was supplied",
            Self::OrderPlacement => "order placement was requested",
            Self::RealMoney => "real-money trading was requested",
            Self::CredentialsNotAccepted => "API credentials were supplied",
        }
    }

    /// Process exit code for this reason.
    ///
    /// Every reason maps to [`EXIT_LIVE_REFUSED`]: a refusal is a
    /// permission boundary, not a typo, whichever way it was asked.
    pub fn exit_code(self) -> i32 {
        match self {
            Self::ExplicitLive
            | Self::LiveEnvironment
            | Self::LiveEndpoint
            | Self::OrderPlacement
            | Self::RealMoney
            | Self::CredentialsNotAccepted => EXIT_LIVE_REFUSED,
        }
    }

    /// Whether this reason implies real funds could have moved.
    pub fn involves_real_funds(self) -> bool {
        matches!(
            self,
            Self::ExplicitLive | Self::LiveEnvironment | Self::LiveEndpoint | Self::RealMoney
        )
    }
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A single live-trading refusal: the reason and what triggered it.
///
/// The trigger is a sanitized copy of the offending token: control
/// characters are removed, the length is capped, and any value after
/// `=` on a credential-like flag is replaced with `<redacted>`, so a
/// refusal message can never leak a secret into a terminal or log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRefusal {
    /// Why the invocation was refused.
    pub reason: RefusalReason,
    /// Sanitized token that triggered the refusal (may be empty).
    pub trigger: String,
}

impl LiveRefusal {
    /// Builds a refusal, sanitizing `trigger` for safe display.
    pub fn new(reason: RefusalReason, trigger: &str) -> Self {
        Self {
            reason,
            trigger: sanitize_trigger(trigger),
        }
    }

    /// Process exit code the CLI should terminate with.
    pub fn exit_code(&self) -> i32 {
        self.reason.exit_code()
    }

    /// Converts the exit code to [`std::process::ExitCode`].
    pub fn to_process_exit_code(&self) -> std::process::ExitCode {
        match u8::try_from(self.exit_code()) {
            Ok(byte) => std::process::ExitCode::from(byte),
            Err(_) => std::process::ExitCode::FAILURE,
        }
    }

    /// One-line refusal summary, suitable for stderr or a log line.
    pub fn one_line(&self) -> String {
        if self.trigger.is_empty() {
            format!(
                "refused: {} (exit {})",
                self.reason.explanation(),
                self.exit_code()
            )
        } else {
            format!(
                "refused: {} via `{}` (exit {})",
                self.reason.explanation(),
                self.trigger,
                self.exit_code()
            )
        }
    }

    /// Full multi-line refusal message for the terminal.
    ///
    /// States what was refused, what Step 3 does instead, and the
    /// safe alternatives. It makes no profit or accuracy claim and
    /// never suggests a way around the refusal.
    pub fn message(&self) -> String {
        let mut out = String::new();
        out.push_str("Live trading is refused in this build.\n");
        out.push_str(&format!("Reason: {}.\n", self.reason.explanation()));
        if !self.trigger.is_empty() {
            out.push_str(&format!("Triggered by: `{}`\n", self.trigger));
        }
        out.push_str(&format!(
            "Step 3 is testnet-only: {} {}, MA crossover (fast 9 / slow 21), \
             Binance Spot testnet data, no API keys, no orders.\n",
            SUPPORTED_SYMBOL, SUPPORTED_TIMEFRAME
        ));
        out.push_str("Nothing was sent anywhere and no order was placed.\n");
        out.push_str("Safe alternatives:\n");
        for alternative in safe_alternatives() {
            out.push_str(&format!("  - {alternative}\n"));
        }
        out.push_str(&format!("Exit code: {}\n", self.exit_code()));
        out
    }

    /// Minimal JSON object describing the refusal.
    ///
    /// Hand-rolled because this module is std-only; string fields are
    /// escaped so the output stays valid for any trigger token.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"refused\":true,\"reason\":\"{}\",\"trigger\":\"{}\",\"exit_code\":{}}}",
            self.reason.name(),
            escape_json(&self.trigger),
            self.exit_code()
        )
    }
}

impl Default for LiveRefusal {
    fn default() -> Self {
        Self {
            reason: RefusalReason::ExplicitLive,
            trigger: String::new(),
        }
    }
}

impl fmt::Display for LiveRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.one_line())
    }
}

impl std::error::Error for LiveRefusal {}

/// Safe things the user can do instead of the refused request.
pub fn safe_alternatives() -> [&'static str; 3] {
    [
        "fetch BTCUSDT 15m candles from Binance Spot testnet",
        "replay stored candles through the MA crossover (9/21) strategy",
        "backtest the MA crossover (9/21) strategy on stored candles",
    ]
}

/// Sanitizes a token for display in a refusal message.
///
/// Removes control characters, redacts the value of credential-like
/// `key=value` tokens, and truncates to [`MAX_TRIGGER_LEN`] chars on
/// a char boundary, appending `...` when truncated.
pub fn sanitize_trigger(trigger: &str) -> String {
    let trimmed = trigger.trim();
    let bare = trimmed.trim_start_matches('-');
    let key = bare.split('=').next().unwrap_or(bare);
    if is_credential_key(&normalize_key(key)) && trimmed.contains('=') {
        let shown_key: String = trimmed.chars().take_while(|c| *c != '=').collect();
        return format!("{shown_key}=<redacted>");
    }
    let cleaned: String = trimmed.chars().filter(|c| !c.is_control()).collect();
    if cleaned.chars().count() > MAX_TRIGGER_LEN {
        let kept: String = cleaned.chars().take(MAX_TRIGGER_LEN).collect();
        format!("{kept}...")
    } else {
        cleaned
    }
}

/// Escapes a string for inclusion inside a JSON string literal.
pub fn escape_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Normalizes a flag key: lowercase, with `_` folded to `-`.
pub fn normalize_key(key: &str) -> String {
    key.trim()
        .trim_start_matches('-')
        .to_ascii_lowercase()
        .replace('_', "-")
}

/// Whether a normalized key names an API credential.
pub fn is_credential_key(normalized_key: &str) -> bool {
    matches!(
        normalized_key,
        "api-key"
            | "apikey"
            | "api-secret"
            | "secret"
            | "secret-key"
            | "access-key"
            | "private-key"
            | "token"
            | "auth-token"
    )
}

/// Whether a value explicitly disables a boolean flag.
pub fn is_disabling_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "false" | "off" | "no" | "0" | "disabled" | "none"
    )
}

/// Whether a value explicitly enables a boolean flag.
pub fn is_enabling_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "on" | "yes" | "1" | "enabled"
    )
}

/// Whether an environment/mode/network value means live trading.
pub fn is_live_environment_value(value: &str) -> bool {
    matches!(
        normalize_key(value).as_str(),
        "live" | "mainnet" | "main-net" | "production" | "prod" | "real" | "real-money"
    )
}

/// Whether an environment/mode/network value is safe for Step 3.
pub fn is_safe_environment_value(value: &str) -> bool {
    matches!(
        normalize_key(value).as_str(),
        "testnet"
            | "test-net"
            | "paper"
            | "paper-trading"
            | "backtest"
            | "replay"
            | "dry-run"
            | "sandbox"
            | "fixture"
            | "offline"
    )
}

/// Whether a bare word (subcommand position) requests live trading
/// or order placement, and if so, why.
pub fn classify_subcommand(word: &str) -> Option<RefusalReason> {
    match normalize_key(word).as_str() {
        "live" | "go-live" | "live-trade" | "live-trading" | "trade-live" => {
            Some(RefusalReason::ExplicitLive)
        }
        "mainnet" | "production" => Some(RefusalReason::LiveEnvironment),
        "order" | "place-order" | "buy" | "sell" | "market-buy" | "market-sell" => {
            Some(RefusalReason::OrderPlacement)
        }
        "real-money" => Some(RefusalReason::RealMoney),
        _ => None,
    }
}

/// Classifies one flag token (`--key` or `--key=value`).
///
/// Returns `Some(reason)` when the flag itself requests something
/// refused, `None` when it is safe or unrelated. Environment-style
/// flags with a separate value (`--env live`) are handled by
/// [`classify_args`], which can see the following token.
pub fn classify_flag(token: &str) -> Option<RefusalReason> {
    let bare = token.trim().trim_start_matches('-');
    let (raw_key, value) = match bare.split_once('=') {
        Some((key, value)) => (key, Some(value)),
        None => (bare, None),
    };
    let key = normalize_key(raw_key);
    let disabled = value.is_some_and(is_disabling_value);

    if is_credential_key(&key) {
        return Some(RefusalReason::CredentialsNotAccepted);
    }
    match key.as_str() {
        "live" | "live-trading" | "enable-live" | "allow-live" | "confirm-live" | "go-live" => {
            if disabled {
                None
            } else {
                Some(RefusalReason::ExplicitLive)
            }
        }
        "no-live" | "disable-live" | "testnet" | "paper" | "dry-run" | "backtest" | "replay" => {
            None
        }
        "mainnet" | "production" | "prod" => {
            if disabled {
                None
            } else {
                Some(RefusalReason::LiveEnvironment)
            }
        }
        "real-money" | "real-funds" => {
            if disabled {
                None
            } else {
                Some(RefusalReason::RealMoney)
            }
        }
        "place-order" | "order" | "buy" | "sell" => Some(RefusalReason::OrderPlacement),
        "env" | "environment" | "mode" | "network" | "venue" => match value {
            Some(v) if is_live_environment_value(v) => Some(RefusalReason::LiveEnvironment),
            _ => None,
        },
        "endpoint" | "host" | "base-url" | "url" => match value {
            Some(v) if is_live_endpoint_value(v) => Some(RefusalReason::LiveEndpoint),
            _ => None,
        },
        _ => None,
    }
}

/// Whether an endpoint value points anywhere other than testnet.
///
/// Fail-closed for exchange-like values: a value mentioning the
/// exchange without mentioning testnet is treated as live. Values
/// with no exchange reference (e.g. a local fixture path) are not
/// this module's concern and return `false`.
pub fn is_live_endpoint_value(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower.contains("testnet") || lower.contains("test-net") {
        return false;
    }
    lower.contains("mainnet") || lower.contains("binance")
}

/// Whether a flag key takes its value from the next argument.
pub fn flag_takes_separate_value(normalized_key: &str) -> bool {
    matches!(
        normalized_key,
        "env"
            | "environment"
            | "mode"
            | "network"
            | "venue"
            | "endpoint"
            | "host"
            | "base-url"
            | "url"
    )
}

/// Classifies a whole argument list (excluding the program name).
///
/// Returns the first refusal found, scanning left to right, or
/// `None` when nothing refused was requested. The scan is
/// fail-closed: safe flags never cancel a live request, so
/// `--testnet --live` and `--live --testnet` both refuse. Empty and
/// malformed input simply yields `None` (other modules own usage
/// errors); this function never panics.
pub fn classify_args(args: &[&str]) -> Option<LiveRefusal> {
    let mut seen_subcommand = false;
    let mut index = 0usize;
    while index < args.len() {
        let token = args[index].trim();
        if token.is_empty() {
            index = index.saturating_add(1);
            continue;
        }
        if token == "--" {
            // Everything after `--` is positional; only a leading
            // live subcommand there still counts as a request.
            if !seen_subcommand {
                if let Some(next) = args.get(index.saturating_add(1)) {
                    if let Some(reason) = classify_subcommand(next) {
                        return Some(LiveRefusal::new(reason, next));
                    }
                }
            }
            return None;
        }
        if let Some(flag) = token.strip_prefix('-') {
            if flag.is_empty() {
                index = index.saturating_add(1);
                continue;
            }
            if let Some(reason) = classify_flag(token) {
                return Some(LiveRefusal::new(reason, token));
            }
            // `--env live` / `--endpoint <value>` style pairs.
            let bare = token.trim_start_matches('-');
            if !bare.contains('=') && flag_takes_separate_value(&normalize_key(bare)) {
                let next = args
                    .get(index.saturating_add(1))
                    .filter(|value| !value.starts_with('-'));
                if let Some(next) = next {
                    let key = normalize_key(bare);
                    let is_endpoint =
                        matches!(key.as_str(), "endpoint" | "host" | "base-url" | "url");
                    let reason = if is_endpoint {
                        if is_live_endpoint_value(next) {
                            Some(RefusalReason::LiveEndpoint)
                        } else {
                            None
                        }
                    } else if is_live_environment_value(next) {
                        Some(RefusalReason::LiveEnvironment)
                    } else {
                        None
                    };
                    if let Some(reason) = reason {
                        return Some(LiveRefusal::new(reason, &format!("{token} {next}")));
                    }
                    // Consume the value so it is not read as a
                    // subcommand (e.g. `--mode backtest`).
                    index = index.saturating_add(1);
                }
            }
            index = index.saturating_add(1);
            continue;
        }
        if !seen_subcommand {
            seen_subcommand = true;
            if let Some(reason) = classify_subcommand(token) {
                return Some(LiveRefusal::new(reason, token));
            }
        }
        index = index.saturating_add(1);
    }
    None
}

/// Convenience wrapper over [`classify_args`] for owned strings,
/// as produced by `std::env::args().skip(1).collect()`.
pub fn classify_owned_args(args: &[String]) -> Option<LiveRefusal> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    classify_args(&refs)
}

/// Exit code for an argument list: [`EXIT_LIVE_REFUSED`] when the
/// invocation is refused, otherwise `None` (not this module's call).
pub fn refusal_exit_code(args: &[&str]) -> Option<i32> {
    classify_args(args).map(|refusal| refusal.exit_code())
}

/// Whether an argument list is refused as a live request.
pub fn is_refused(args: &[&str]) -> bool {
    classify_args(args).is_some()
}

/// Maps a refusal reason to its exit code (free-function form).
pub fn exit_code_for(reason: RefusalReason) -> i32 {
    reason.exit_code()
}

/// Whether a numeric exit code means "live trading refused".
pub fn is_live_refusal_code(code: i32) -> bool {
    code == EXIT_LIVE_REFUSED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_live_flag_and_subcommand_refuse() {
        let by_flag = classify_args(&["fetch", "--live"]).expect("flag refused");
        assert_eq!(by_flag.reason, RefusalReason::ExplicitLive);
        assert_eq!(by_flag.exit_code(), EXIT_LIVE_REFUSED);
        let by_word = classify_args(&["live"]).expect("subcommand refused");
        assert_eq!(by_word.reason, RefusalReason::ExplicitLive);
        let by_confirm = classify_args(&["--confirm-live=true"]).expect("confirm refused");
        assert_eq!(by_confirm.reason, RefusalReason::ExplicitLive);
    }

    #[test]
    fn safe_invocations_are_not_refused() {
        assert!(classify_args(&[]).is_none());
        assert!(classify_args(&["fetch", "--symbol", "BTCUSDT", "--tf", "15m"]).is_none());
        assert!(classify_args(&["backtest", "--fast", "9", "--slow", "21"]).is_none());
        assert!(classify_args(&["replay", "--dry-run", "--testnet"]).is_none());
        assert!(classify_args(&["fetch", "--env=testnet"]).is_none());
        assert!(classify_args(&["fetch", "--env", "testnet"]).is_none());
        assert!(classify_args(&["fetch", "--mode", "backtest"]).is_none());
        assert!(classify_args(&["fetch", "--live=false"]).is_none());
        assert!(classify_args(&["fetch", "--no-live"]).is_none());
        assert!(!is_refused(&["status"]));
    }

    #[test]
    fn live_environment_forms_refuse() {
        for args in [
            vec!["fetch", "--env=live"],
            vec!["fetch", "--env", "mainnet"],
            vec!["fetch", "--mode=production"],
            vec!["fetch", "--network", "prod"],
            vec!["fetch", "--mainnet"],
            vec!["mainnet"],
        ] {
            let refusal = classify_args(&args).expect("live env refused");
            assert_eq!(refusal.reason, RefusalReason::LiveEnvironment);
            assert_eq!(refusal_exit_code(&args), Some(77));
        }
    }

    #[test]
    fn orders_real_money_and_credentials_refuse() {
        assert_eq!(
            classify_args(&["buy", "BTCUSDT"]).map(|r| r.reason),
            Some(RefusalReason::OrderPlacement)
        );
        assert_eq!(
            classify_args(&["--place-order"]).map(|r| r.reason),
            Some(RefusalReason::OrderPlacement)
        );
        assert_eq!(
            classify_args(&["fetch", "--real-money"]).map(|r| r.reason),
            Some(RefusalReason::RealMoney)
        );
        assert_eq!(
            classify_args(&["fetch", "--api-key", "whatever"]).map(|r| r.reason),
            Some(RefusalReason::CredentialsNotAccepted)
        );
    }

    #[test]
    fn credential_values_are_never_echoed() {
        let refusal =
            classify_args(&["fetch", "--api-secret=hunter2value"]).expect("credentials refused");
        assert_eq!(refusal.trigger, "--api-secret=<redacted>");
        assert!(!refusal.message().contains("hunter2value"));
        assert!(!refusal.to_json().contains("hunter2value"));
        assert!(!refusal.one_line().contains("hunter2value"));
    }

    #[test]
    fn safe_flags_never_cancel_a_live_request() {
        assert!(is_refused(&["fetch", "--testnet", "--live"]));
        assert!(is_refused(&["fetch", "--live", "--testnet"]));
        assert!(is_refused(&["fetch", "--dry-run", "--env=live"]));
        assert!(is_refused(&["live", "--dry-run"]));
        assert!(is_refused(&["fetch", "--env", "--live"]));
    }

    #[test]
    fn endpoint_classification_is_fail_closed() {
        assert!(is_live_endpoint_value("https://example.invalid/mainnet"));
        assert!(is_live_endpoint_value(
            "wss://stream.example.invalid/binance"
        ));
        assert!(!is_live_endpoint_value("https://testnet.example.invalid"));
        assert!(!is_live_endpoint_value("fixtures/btcusdt-15m.json"));
        let args = ["fetch", "--endpoint", "https://example.invalid/mainnet"];
        let refusal = classify_args(&args).expect("live endpoint refused");
        assert_eq!(refusal.reason, RefusalReason::LiveEndpoint);
        assert!(classify_args(&["fetch", "--endpoint=https://testnet.example.invalid"]).is_none());
    }

    #[test]
    fn message_states_scope_alternatives_and_code() {
        let refusal = LiveRefusal::new(RefusalReason::ExplicitLive, "--live");
        let message = refusal.message();
        assert!(message.contains("Live trading is refused"));
        assert!(message.contains("BTCUSDT"));
        assert!(message.contains("15m"));
        assert!(message.contains("no API keys, no orders"));
        assert!(message.contains("backtest"));
        assert!(message.contains("Exit code: 77"));
        assert!(refusal.one_line().contains("exit 77"));
        assert_eq!(format!("{refusal}"), refusal.one_line());
    }

    #[test]
    fn every_reason_maps_to_the_refusal_code() {
        for reason in RefusalReason::all() {
            assert_eq!(reason.exit_code(), EXIT_LIVE_REFUSED);
            assert_eq!(exit_code_for(reason), 77);
            assert!(!reason.name().is_empty());
            assert!(!reason.explanation().is_empty());
        }
        assert!(is_live_refusal_code(77));
        assert!(!is_live_refusal_code(EXIT_SUCCESS));
        assert!(!is_live_refusal_code(EXIT_USAGE_ERROR));
        assert!(RefusalReason::RealMoney.involves_real_funds());
        assert!(!RefusalReason::OrderPlacement.involves_real_funds());
    }

    #[test]
    fn malformed_input_never_panics() {
        assert!(classify_args(&["", " ", "-", "--"]).is_none());
        assert!(classify_args(&["--env"]).is_none());
        assert!(classify_args(&["--=live", "--===", "---"]).is_none());
        assert!(classify_args(&["fetch", "--", "notes.txt"]).is_none());
        assert!(is_refused(&["--", "live"]));
        let owned = vec!["fetch".to_string(), "--live".to_string()];
        assert!(classify_owned_args(&owned).is_some());
    }

    #[test]
    fn sanitize_and_json_escape_are_safe() {
        let long = "x".repeat(200);
        let sanitized = sanitize_trigger(&long);
        assert_eq!(sanitized.chars().count(), MAX_TRIGGER_LEN + 3);
        assert!(sanitized.ends_with("..."));
        assert_eq!(sanitize_trigger("--live\n"), "--live");
        assert_eq!(escape_json("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
        let refusal = LiveRefusal::new(RefusalReason::ExplicitLive, "--live\"x");
        assert!(refusal.to_json().contains("\\\""));
        assert!(refusal.to_json().contains("\"exit_code\":77"));
    }

    #[test]
    fn value_helpers_classify_correctly() {
        assert!(is_disabling_value("False"));
        assert!(is_disabling_value(" off "));
        assert!(!is_disabling_value("true"));
        assert!(is_enabling_value("YES"));
        assert!(!is_enabling_value("no"));
        assert!(is_live_environment_value("MainNet"));
        assert!(!is_live_environment_value("testnet"));
        assert!(is_safe_environment_value("paper"));
        assert!(!is_safe_environment_value("live"));
        assert_eq!(normalize_key("--API_KEY"), "api-key");
        assert!(is_credential_key("api-key"));
        assert!(!is_credential_key("symbol"));
        assert_eq!(safe_alternatives().len(), 3);
        assert_eq!(LiveRefusal::default().exit_code(), 77);
    }
}
