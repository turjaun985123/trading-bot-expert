//! Environment guard: refuse every live-mode flag, value, and endpoint.
//!
//! Step 2 of Trading Bot Expert is testnet/paper/backtest only. There is no
//! live trading in this build, no API keys, and no profit or accuracy claim.
//! This module is the fail-closed gate that enforces that boundary before
//! any other configuration is trusted:
//!
//! * [`AllowedEnvironment`] has no live variant, so a live environment is
//!   unrepresentable once parsing succeeds.
//! * Live spellings (`live`, `production`, `mainnet`, `real-money`, ...)
//!   are refused wherever they appear: as an environment value, as a flag
//!   (`--live`, `--enable-live-trading`), as a flag value (`--env=live`,
//!   `--mode live`), as a bare argument, or in an environment-variable pair
//!   (`TRADING_ENV=production`, `ENABLE_LIVE=1`).
//! * Explicitly disabling live mode is allowed: `--live=false`,
//!   `ENABLE_LIVE=0`, and `--no-live` all pass.
//! * Unknown environment values are refused rather than guessed at, so a
//!   typo cannot silently select an unintended mode.
//! * The only Binance host accepted is the Spot testnet host
//!   (`testnet.binance.vision`); every other Binance host is refused.
//!
//! The guard is pure and standalone: it inspects strings the caller already
//! has (arguments, environment pairs, endpoint text) and performs no I/O,
//! no network access, and no environment reads of its own. Callers decide
//! where the strings came from; this module decides whether they may pass.

use std::fmt;

/// The only Binance host this build may talk to: Spot testnet.
pub const TESTNET_BINANCE_HOST: &str = "testnet.binance.vision";

/// Normalized environment values that are allowed, in sorted order.
///
/// Every entry here must parse successfully through [`parse_environment`];
/// the tests enforce that the list and the parser stay in sync.
pub const ALLOWED_ENVIRONMENTS: &[&str] = &[
    "backtest",
    "demo",
    "dev",
    "development",
    "dry-run",
    "historical",
    "local",
    "paper",
    "paper-trading",
    "sandbox",
    "sim",
    "simulation",
    "staging",
    "test",
    "testing",
    "testnet",
];

/// Normalized environment values that mean live trading and are refused.
pub const LIVE_ENVIRONMENTS: &[&str] = &[
    "live",
    "live-trading",
    "mainnet",
    "prod",
    "production",
    "real",
    "real-money",
    "real-trading",
];

/// Normalized flag names that switch live trading on when present.
///
/// A flag from this list is refused unless its value explicitly disables
/// it (see [`is_false_value`]), so `--live=false` passes and `--live`,
/// `--live=true`, and `--live=1` do not.
pub const LIVE_FLAG_NAMES: &[&str] = &[
    "allow-live",
    "allow-live-trading",
    "enable-live",
    "enable-live-trading",
    "go-live",
    "live",
    "live-mode",
    "live-trading",
    "mainnet",
    "prod",
    "production",
    "real",
    "real-money",
    "trading-live",
    "use-live",
];

/// Normalized keys whose value names an environment and must be checked.
///
/// Covers CLI flags (`--env`, `--mode`, `--network`) and, after
/// normalization, environment variables (`TRADING_ENV` becomes
/// `trading-env`, `NODE_ENV` becomes `node-env`).
pub const ENVIRONMENT_KEYS: &[&str] = &[
    "app-env",
    "binance-env",
    "binance-network",
    "env",
    "environment",
    "exchange-env",
    "mode",
    "network",
    "node-env",
    "profile",
    "tbe-env",
    "tbe-mode",
    "trading-env",
    "trading-environment",
    "trading-mode",
    "venue",
];

/// Values that explicitly switch a boolean flag off.
pub const FALSE_VALUES: &[&str] = &["0", "disabled", "false", "no", "off"];

/// Values that explicitly switch a boolean flag on.
pub const TRUE_VALUES: &[&str] = &["1", "enabled", "on", "true", "yes"];

/// An environment this build is allowed to run in.
///
/// There is deliberately no live variant: after [`parse_environment`]
/// succeeds, downstream code cannot even name a live mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AllowedEnvironment {
    /// Exchange testnet with play-money funds (the default).
    #[default]
    Testnet,
    /// Local paper trading against simulated fills.
    Paper,
    /// Historical backtesting; no orders leave the process.
    Backtest,
    /// Local development sandbox.
    Sandbox,
}

impl AllowedEnvironment {
    /// The canonical normalized name of this environment.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Testnet => "testnet",
            Self::Paper => "paper",
            Self::Backtest => "backtest",
            Self::Sandbox => "sandbox",
        }
    }

    /// Whether this environment can place orders on a real-money venue.
    ///
    /// Always `false` in this build; the method exists so call sites read
    /// as an explicit check rather than an assumption.
    #[must_use]
    pub fn is_live(&self) -> bool {
        false
    }
}

impl fmt::Display for AllowedEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why the guard refused an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardError {
    /// A checked value was empty or missing where one was required.
    EmptyValue {
        /// Where the value came from, e.g. `env` or `endpoint`.
        source: String,
    },
    /// A value named a live environment.
    LiveModeRefused {
        /// Where the value came from, e.g. `trading-env` or `argument`.
        source: String,
        /// The offending value, as supplied.
        value: String,
    },
    /// A flag that enables live trading was present and not disabled.
    LiveFlagRefused {
        /// The offending flag, as supplied.
        flag: String,
    },
    /// An endpoint pointed at a live venue.
    LiveEndpointRefused {
        /// The offending endpoint, as supplied.
        endpoint: String,
    },
    /// An environment value was not recognized; refused fail-closed.
    UnknownEnvironment {
        /// Where the value came from.
        source: String,
        /// The unrecognized value, as supplied.
        value: String,
    },
}

impl GuardError {
    /// Whether this refusal is specifically about live mode being requested.
    #[must_use]
    pub fn is_live_refusal(&self) -> bool {
        matches!(
            self,
            Self::LiveModeRefused { .. }
                | Self::LiveFlagRefused { .. }
                | Self::LiveEndpointRefused { .. }
        )
    }
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyValue { source } => {
                write!(f, "missing value for {source}: an environment is required")
            }
            Self::LiveModeRefused { source, value } => write!(
                f,
                "live mode refused: {source}={value:?} requests live trading, \
                 but this build is testnet/paper/backtest only"
            ),
            Self::LiveFlagRefused { flag } => write!(
                f,
                "live mode refused: flag {flag:?} enables live trading, \
                 but this build is testnet/paper/backtest only"
            ),
            Self::LiveEndpointRefused { endpoint } => write!(
                f,
                "live endpoint refused: {endpoint:?} is not the Binance \
                 Spot testnet host {TESTNET_BINANCE_HOST}"
            ),
            Self::UnknownEnvironment { source, value } => write!(
                f,
                "unknown environment: {source}={value:?} is not one of \
                 testnet, paper, backtest, or sandbox"
            ),
        }
    }
}

impl std::error::Error for GuardError {}

/// Summary of a successful guard sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuardReport {
    /// How many entries were examined in total.
    pub checked: usize,
    /// Labels of the relevant entries that passed, in input order.
    pub allowed: Vec<String>,
}

impl GuardReport {
    /// An empty report.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one examined entry, optionally labelling it as allowed.
    pub fn record(&mut self, allowed_label: Option<&str>) {
        self.checked = self.checked.checked_add(1).unwrap_or(usize::MAX);
        if let Some(label) = allowed_label {
            self.allowed.push(label.to_string());
        }
    }
}

/// Normalize a flag name, key, or value for comparison.
///
/// Trims whitespace and surrounding quotes, strips leading dashes, lowercases
/// ASCII, and folds `_`, spaces, and repeated dashes into single dashes, so
/// `--Trading_Env`, `TRADING_ENV`, and `trading env` all become
/// `trading-env`. Empty and all-dash inputs normalize to an empty string.
#[must_use]
pub fn normalize_token(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches(['"', '\'']).trim_start_matches('-');
    let mut out = String::with_capacity(trimmed.len());
    let mut last_was_dash = true;
    for ch in trimmed.chars() {
        if ch == '_' || ch == '-' || ch.is_whitespace() {
            if !last_was_dash {
                out.push('-');
                last_was_dash = true;
            }
        } else {
            out.extend(ch.to_lowercase());
            last_was_dash = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Whether a normalized token contains a live segment such as `live`,
/// `mainnet`, `production`, or the phrase `real-money`.
///
/// Segment-wise matching means `alive` and `liverpool` do not trip the
/// guard, while `enable-live-trading` and `allow-real-money` do.
#[must_use]
pub fn has_live_segment(normalized: &str) -> bool {
    normalized.contains("real-money")
        || normalized
            .split('-')
            .any(|segment| matches!(segment, "live" | "mainnet" | "prod" | "production"))
}

/// Whether a raw value names a live environment.
#[must_use]
pub fn is_live_token(raw: &str) -> bool {
    let normalized = normalize_token(raw);
    LIVE_ENVIRONMENTS.contains(&normalized.as_str()) || has_live_segment(&normalized)
}

/// Whether a raw value names an allowed environment.
#[must_use]
pub fn is_allowed_token(raw: &str) -> bool {
    ALLOWED_ENVIRONMENTS.contains(&normalize_token(raw).as_str())
}

/// Whether a raw value explicitly disables a boolean flag.
#[must_use]
pub fn is_false_value(raw: &str) -> bool {
    FALSE_VALUES.contains(&normalize_token(raw).as_str())
}

/// Whether a raw value explicitly enables a boolean flag.
#[must_use]
pub fn is_true_value(raw: &str) -> bool {
    TRUE_VALUES.contains(&normalize_token(raw).as_str())
}

/// Whether a normalized flag name is a negated live flag such as
/// `no-live` or `disable-live-trading`.
#[must_use]
pub fn is_negated_live_flag(normalized_name: &str) -> bool {
    normalized_name
        .strip_prefix("no-")
        .or_else(|| normalized_name.strip_prefix("disable-"))
        .or_else(|| normalized_name.strip_prefix("disallow-"))
        .is_some_and(|rest| LIVE_FLAG_NAMES.contains(&rest) || has_live_segment(rest))
}

/// Whether a normalized flag name is relevant to this guard at all.
#[must_use]
pub fn is_relevant_flag(normalized_name: &str) -> bool {
    ENVIRONMENT_KEYS.contains(&normalized_name)
        || LIVE_FLAG_NAMES.contains(&normalized_name)
        || is_negated_live_flag(normalized_name)
        || has_live_segment(normalized_name)
}

/// Whether a normalized flag name may consume the following argument as
/// its value (environment keys and live switches do; others do not).
#[must_use]
pub fn flag_takes_value(normalized_name: &str) -> bool {
    is_relevant_flag(normalized_name)
}

/// Parse an environment value, refusing live and unknown values.
///
/// `source` labels where the value came from and is carried into any
/// error, so a refusal can name the exact flag or variable at fault.
pub fn check_value(source: &str, raw: &str) -> Result<AllowedEnvironment, GuardError> {
    let normalized = normalize_token(raw);
    if normalized.is_empty() {
        return Err(GuardError::EmptyValue {
            source: source.to_string(),
        });
    }
    if is_live_token(&normalized) {
        return Err(GuardError::LiveModeRefused {
            source: source.to_string(),
            value: raw.trim().to_string(),
        });
    }
    let environment = match normalized.as_str() {
        "testnet" => AllowedEnvironment::Testnet,
        "paper" | "paper-trading" | "demo" | "dry-run" | "sim" | "simulation" => {
            AllowedEnvironment::Paper
        }
        "backtest" | "historical" => AllowedEnvironment::Backtest,
        "sandbox" | "dev" | "development" | "local" | "staging" | "test" | "testing" => {
            AllowedEnvironment::Sandbox
        }
        _ => {
            return Err(GuardError::UnknownEnvironment {
                source: source.to_string(),
                value: raw.trim().to_string(),
            });
        }
    };
    Ok(environment)
}

/// Parse an environment value with a generic source label.
///
/// Equivalent to `check_value("environment", raw)`.
pub fn parse_environment(raw: &str) -> Result<AllowedEnvironment, GuardError> {
    check_value("environment", raw)
}

/// Check one flag, with an optional separate value.
///
/// Handles `--live`, `--live=false`, `--env=live`, and a flag/value pair
/// such as `("--mode", Some("live"))`. Unrelated flags pass untouched;
/// environment keys must carry an allowed value; live switches pass only
/// when explicitly disabled, and negated switches (`--no-live`) pass
/// unless explicitly disabled themselves.
pub fn check_flag(flag: &str, value: Option<&str>) -> Result<(), GuardError> {
    let trimmed = flag.trim();
    let (name_part, inline_value) = match trimmed.split_once('=') {
        Some((name, inline)) => (name, Some(inline)),
        None => (trimmed, None),
    };
    let name = normalize_token(name_part);
    if name.is_empty() {
        return Err(GuardError::EmptyValue {
            source: "flag".to_string(),
        });
    }
    let effective_value = inline_value.or(value);

    if is_negated_live_flag(&name) {
        // `--no-live=false` re-enables live mode by double negation.
        if effective_value.is_some_and(is_false_value) {
            return Err(GuardError::LiveFlagRefused {
                flag: trimmed.to_string(),
            });
        }
        return Ok(());
    }

    if LIVE_FLAG_NAMES.contains(&name.as_str()) || has_live_segment(&name) {
        if effective_value.is_some_and(is_false_value) {
            return Ok(());
        }
        return Err(GuardError::LiveFlagRefused {
            flag: trimmed.to_string(),
        });
    }

    if ENVIRONMENT_KEYS.contains(&name.as_str()) {
        match effective_value {
            Some(raw) => {
                check_value(&name, raw)?;
                Ok(())
            }
            None => Err(GuardError::EmptyValue { source: name }),
        }
    } else {
        Ok(())
    }
}

/// Extract the host from an endpoint string, lowercased.
///
/// Accepts full URLs (`https://testnet.binance.vision/api`), host/path
/// strings, and bare hosts. Userinfo, ports, paths, queries, and fragments
/// are stripped. Returns an empty string for empty input.
#[must_use]
pub fn endpoint_host(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
    let after_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, rest)| rest);
    let host = host_and_port
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_matches(['[', ']']);
    host.to_ascii_lowercase()
}

/// Check an endpoint string against the testnet-only rule.
///
/// The Binance Spot testnet host passes. Any other Binance host, and any
/// host advertising `mainnet`, `live`, or `production`, is refused.
/// Unrelated hosts pass: this guard polices live-trading venues, and the
/// market-agnostic core may still fetch public data elsewhere.
pub fn check_endpoint(endpoint: &str) -> Result<(), GuardError> {
    let host = endpoint_host(endpoint);
    if host.is_empty() {
        return Err(GuardError::EmptyValue {
            source: "endpoint".to_string(),
        });
    }
    if host == TESTNET_BINANCE_HOST {
        return Ok(());
    }
    let advertises_live = host.contains("mainnet")
        || host.contains("production")
        || host == "live"
        || host.starts_with("live.")
        || host.contains(".live.");
    if host.contains("binance") || advertises_live {
        return Err(GuardError::LiveEndpointRefused {
            endpoint: endpoint.trim().to_string(),
        });
    }
    Ok(())
}

/// Check a full argument list, refusing any live request within it.
///
/// Environment and live flags may take their value inline (`--env=live`)
/// or as the following argument (`--env live`, `--live false`). A bare
/// argument that exactly names a live environment (for example a `live`
/// subcommand) is also refused. Empty arguments are ignored.
pub fn check_args(args: &[String]) -> Result<GuardReport, GuardError> {
    let mut report = GuardReport::new();
    let mut index = 0_usize;
    while index < args.len() {
        let arg = args[index].trim();
        index = index.checked_add(1).unwrap_or(usize::MAX);
        if arg.is_empty() || arg == "--" {
            continue;
        }
        if let Some(flag_body) = arg.strip_prefix('-') {
            if flag_body.is_empty() {
                continue;
            }
            let name_part = arg.split('=').next().unwrap_or_default();
            let name = normalize_token(name_part);
            let has_inline_value = arg.contains('=');
            let mut separate_value: Option<&str> = None;
            if !has_inline_value && flag_takes_value(&name) && index < args.len() {
                let next = args[index].trim();
                if !next.is_empty() && !next.starts_with('-') {
                    separate_value = Some(next);
                    index = index.checked_add(1).unwrap_or(usize::MAX);
                }
            }
            check_flag(arg, separate_value)?;
            if is_relevant_flag(&name) {
                report.record(Some(&name));
            } else {
                report.record(None);
            }
        } else if is_live_token(arg) {
            return Err(GuardError::LiveModeRefused {
                source: "argument".to_string(),
                value: arg.to_string(),
            });
        } else {
            report.record(None);
        }
    }
    Ok(report)
}

/// Check environment-variable style key/value pairs.
///
/// Keys naming an environment (`TRADING_ENV`, `BINANCE_NETWORK`, any key
/// ending in `-env`, `-environment`, `-mode`, or `-network`) must hold an
/// allowed value. Live switches (`ENABLE_LIVE`, `ALLOW_LIVE_TRADING`)
/// must be explicitly off. Endpoint keys (containing `url`, `endpoint`,
/// or `host`) must satisfy [`check_endpoint`]. Other pairs are counted
/// but otherwise ignored; an empty key is refused as malformed.
pub fn check_env_pairs(pairs: &[(String, String)]) -> Result<GuardReport, GuardError> {
    let mut report = GuardReport::new();
    for (key, value) in pairs {
        let name = normalize_token(key);
        if name.is_empty() {
            return Err(GuardError::EmptyValue {
                source: "environment key".to_string(),
            });
        }
        let names_environment = ENVIRONMENT_KEYS.contains(&name.as_str())
            || name.ends_with("-env")
            || name.ends_with("-environment")
            || name.ends_with("-mode")
            || name.ends_with("-network");
        let names_endpoint =
            name.contains("url") || name.contains("endpoint") || name.contains("host");
        if names_environment {
            check_value(&name, value)?;
            report.record(Some(&name));
        } else if is_relevant_flag(&name) {
            check_flag(key, Some(value))?;
            report.record(Some(&name));
        } else if names_endpoint {
            check_endpoint(value)?;
            report.record(Some(&name));
        } else {
            report.record(None);
        }
    }
    Ok(report)
}

/// A stateful guard that accumulates how much it has checked.
///
/// Useful at startup: run arguments, environment pairs, and endpoints
/// through one guard, then log [`EnvGuard::checked_total`] as evidence
/// that the sweep actually ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvGuard {
    /// Total entries examined across every successful sweep.
    pub checked_total: usize,
}

impl EnvGuard {
    /// A fresh guard that has checked nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a finished report to the running total.
    pub fn absorb(&mut self, report: &GuardReport) {
        self.checked_total = self
            .checked_total
            .checked_add(report.checked)
            .unwrap_or(usize::MAX);
    }

    /// Check an argument list and absorb the report. See [`check_args`].
    pub fn check_args(&mut self, args: &[String]) -> Result<GuardReport, GuardError> {
        let report = check_args(args)?;
        self.absorb(&report);
        Ok(report)
    }

    /// Check environment pairs and absorb the report.
    /// See [`check_env_pairs`].
    pub fn check_env_pairs(
        &mut self,
        pairs: &[(String, String)],
    ) -> Result<GuardReport, GuardError> {
        let report = check_env_pairs(pairs)?;
        self.absorb(&report);
        Ok(report)
    }

    /// Check one endpoint. See [`check_endpoint`].
    pub fn check_endpoint(&mut self, endpoint: &str) -> Result<(), GuardError> {
        check_endpoint(endpoint)?;
        self.checked_total = self.checked_total.checked_add(1).unwrap_or(usize::MAX);
        Ok(())
    }

    /// Parse one environment value. See [`parse_environment`].
    pub fn parse_environment(&mut self, raw: &str) -> Result<AllowedEnvironment, GuardError> {
        let environment = parse_environment(raw)?;
        self.checked_total = self.checked_total.checked_add(1).unwrap_or(usize::MAX);
        Ok(environment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn allowed_environments_parse_and_live_ones_are_refused() {
        for allowed in ALLOWED_ENVIRONMENTS {
            let parsed = parse_environment(allowed);
            assert!(parsed.is_ok(), "{allowed} should parse: {parsed:?}");
            assert!(!parsed.expect("checked above").is_live());
        }
        for live in LIVE_ENVIRONMENTS {
            let parsed = parse_environment(live);
            assert!(
                matches!(parsed, Err(GuardError::LiveModeRefused { .. })),
                "{live} should be refused as live: {parsed:?}"
            );
        }
        assert_eq!(
            parse_environment(" TestNet "),
            Ok(AllowedEnvironment::Testnet)
        );
        assert_eq!(
            parse_environment("paper_trading"),
            Ok(AllowedEnvironment::Paper)
        );
        assert_eq!(
            parse_environment("BACKTEST"),
            Ok(AllowedEnvironment::Backtest)
        );
        assert_eq!(AllowedEnvironment::default(), AllowedEnvironment::Testnet);
    }

    #[test]
    fn unknown_and_empty_environments_fail_closed() {
        assert!(matches!(
            parse_environment(""),
            Err(GuardError::EmptyValue { .. })
        ));
        assert!(matches!(
            parse_environment("   "),
            Err(GuardError::EmptyValue { .. })
        ));
        assert!(matches!(
            parse_environment("moon"),
            Err(GuardError::UnknownEnvironment { .. })
        ));
        // Segment matching: near-miss words are unknown, not live.
        assert!(!is_live_token("alive"));
        assert!(matches!(
            parse_environment("alive"),
            Err(GuardError::UnknownEnvironment { .. })
        ));
        assert!(is_live_token("enable-live-trading"));
    }

    #[test]
    fn live_flags_are_refused_unless_explicitly_disabled() {
        for flag in ["--live", "--enable-live", "--mainnet", "--real-money"] {
            let result = check_flag(flag, None);
            assert!(
                matches!(result, Err(GuardError::LiveFlagRefused { .. })),
                "{flag} should be refused: {result:?}"
            );
        }
        assert!(check_flag("--live=true", None).is_err());
        assert!(check_flag("--live", Some("1")).is_err());
        assert!(check_flag("--allow-live-trading=yes", None).is_err());
        // Explicitly off is fine, in every spelling.
        assert!(check_flag("--live=false", None).is_ok());
        assert!(check_flag("--live", Some("off")).is_ok());
        assert!(check_flag("ENABLE_LIVE", Some("0")).is_ok());
        assert!(check_flag("--no-live", None).is_ok());
        assert!(check_flag("--disable-live-trading", None).is_ok());
        // Double negation re-enables live and is refused.
        assert!(check_flag("--no-live=false", None).is_err());
        // Unrelated flags pass untouched.
        assert!(check_flag("--verbose", None).is_ok());
        assert!(check_flag("--config", Some("bot.toml")).is_ok());
    }

    #[test]
    fn environment_flags_must_hold_allowed_values() {
        assert!(check_flag("--env=testnet", None).is_ok());
        assert!(check_flag("--mode", Some("paper")).is_ok());
        assert!(check_flag("--network=sandbox", None).is_ok());
        assert!(matches!(
            check_flag("--env=live", None),
            Err(GuardError::LiveModeRefused { .. })
        ));
        assert!(matches!(
            check_flag("--mode", Some("production")),
            Err(GuardError::LiveModeRefused { .. })
        ));
        assert!(matches!(
            check_flag("--env", None),
            Err(GuardError::EmptyValue { .. })
        ));
        assert!(matches!(
            check_flag("", None),
            Err(GuardError::EmptyValue { .. })
        ));
    }

    #[test]
    fn check_args_sweeps_a_whole_command_line() {
        let ok = check_args(&strings(&[
            "run",
            "--env",
            "testnet",
            "--live=false",
            "--verbose",
        ]));
        let report = ok.expect("testnet command line should pass");
        assert_eq!(report.checked, 4);
        assert_eq!(report.allowed, strings(&["env", "live"]));

        assert!(check_args(&strings(&["run", "--env", "live"])).is_err());
        assert!(check_args(&strings(&["run", "--mode=mainnet"])).is_err());
        assert!(check_args(&strings(&["live"])).is_err());
        assert!(check_args(&strings(&["run", "--enable-live"])).is_err());
        // Empty input is a clean, empty sweep rather than a panic.
        let empty = check_args(&[]).expect("empty args should pass");
        assert_eq!(empty.checked, 0);
        assert!(empty.allowed.is_empty());
    }

    #[test]
    fn check_env_pairs_catches_live_variables() {
        let ok = check_env_pairs(&pairs(&[
            ("TRADING_ENV", "testnet"),
            ("ENABLE_LIVE", "false"),
            ("BINANCE_BASE_URL", "https://testnet.binance.vision"),
            ("HOME", "/home/example"),
        ]));
        let report = ok.expect("testnet environment should pass");
        assert_eq!(report.checked, 4);
        assert_eq!(report.allowed.len(), 3);

        assert!(check_env_pairs(&pairs(&[("TRADING_ENV", "production")])).is_err());
        assert!(check_env_pairs(&pairs(&[("ENABLE_LIVE", "1")])).is_err());
        assert!(check_env_pairs(&pairs(&[("NODE_ENV", "production")])).is_err());
        assert!(check_env_pairs(&pairs(&[("", "testnet")])).is_err());
        let empty = check_env_pairs(&[]).expect("empty pairs should pass");
        assert_eq!(empty.checked, 0);
    }

    #[test]
    fn only_the_testnet_binance_host_passes() {
        assert!(check_endpoint("https://testnet.binance.vision").is_ok());
        assert!(check_endpoint("https://testnet.binance.vision/api/v3").is_ok());
        assert!(check_endpoint("testnet.binance.vision:443").is_ok());
        // Built by concatenation so no live URL sits in this source file.
        let live_host = ["https://api", ".binance", ".com"].concat();
        assert!(matches!(
            check_endpoint(&live_host),
            Err(GuardError::LiveEndpointRefused { .. })
        ));
        assert!(check_endpoint("https://mainnet.example.com").is_err());
        assert!(check_endpoint("https://live.example.com").is_err());
        assert!(check_endpoint("https://example.com/data").is_ok());
        assert!(matches!(
            check_endpoint(""),
            Err(GuardError::EmptyValue { .. })
        ));
        assert_eq!(
            endpoint_host("https://user@testnet.binance.vision:8443/x?y=1"),
            TESTNET_BINANCE_HOST
        );
        assert_eq!(endpoint_host(""), "");
    }

    #[test]
    fn guard_accumulates_checked_total_and_errors_describe_themselves() {
        let mut guard = EnvGuard::new();
        assert_eq!(guard.checked_total, 0);
        guard
            .check_args(&strings(&["--env=testnet"]))
            .expect("testnet args should pass");
        guard
            .check_endpoint("https://testnet.binance.vision")
            .expect("testnet endpoint should pass");
        let environment = guard
            .parse_environment("paper")
            .expect("paper should parse");
        assert_eq!(environment, AllowedEnvironment::Paper);
        assert_eq!(guard.checked_total, 3);

        let error = parse_environment("live").expect_err("live must be refused");
        assert!(error.is_live_refusal());
        let message = error.to_string();
        assert!(message.contains("live mode refused"), "{message}");
        assert!(message.contains("testnet"), "{message}");
    }

    #[test]
    fn normalization_folds_case_separators_and_dashes() {
        assert_eq!(normalize_token("--Trading_Env"), "trading-env");
        assert_eq!(normalize_token("  REAL MONEY "), "real-money");
        assert_eq!(normalize_token("---"), "");
        assert_eq!(normalize_token(""), "");
        assert!(is_true_value("YES"));
        assert!(is_false_value("Off"));
        assert!(!is_true_value("maybe"));
        assert!(!is_false_value("maybe"));
    }
}
