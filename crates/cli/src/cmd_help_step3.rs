//! Help text for the Step 3 CLI commands.
//!
//! Step 3 covers fetching Binance Spot testnet candles, replaying a
//! stored candle series, summarising an MA-crossover backtest, and the
//! `status`, `live`, and `kill` safety commands. The owner gate for
//! this step is BTCUSDT on the 15m timeframe with a fast 9 / slow 21
//! moving-average crossover as the first strategy.
//!
//! Safety posture, repeated in the rendered help so it cannot be
//! missed: Binance Spot TESTNET only (`testnet.binance.vision`), no
//! API keys, no orders are placed by any Step 3 command, and `live`
//! is refused outright. Backtest output is a measurement over past or
//! synthetic data, never a profit or accuracy claim.
//!
//! This module is pure text logic: standard library only, no network
//! or file I/O, and no panics on empty or malformed input.

/// Default trading pair for Step 3 commands.
pub const DEFAULT_SYMBOL: &str = "BTCUSDT";

/// Default candle timeframe for Step 3 commands.
pub const DEFAULT_TIMEFRAME: &str = "15m";

/// Fast moving-average period of the first Step 3 strategy.
pub const DEFAULT_FAST_PERIOD: usize = 9;

/// Slow moving-average period of the first Step 3 strategy.
pub const DEFAULT_SLOW_PERIOD: usize = 21;

/// The only market-data host Step 3 may talk to: Binance Spot testnet.
pub const TESTNET_HOST: &str = "testnet.binance.vision";

/// Default program name shown in usage lines when none is supplied.
pub const DEFAULT_PROGRAM: &str = "trading-bot";

/// Safety notice shown at the top of the command index.
pub const SAFETY_NOTICE: &str = "Binance Spot TESTNET only (testnet.binance.vision). \
    No API keys. No orders are placed. Live trading is refused.";

/// One of the six Step 3 commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step3Command {
    /// Fetch testnet klines into the local candle store.
    Fetch,
    /// Replay stored candles through the strategy deterministically.
    Replay,
    /// Summarise a completed MA-crossover backtest.
    BacktestSummary,
    /// Show session, store, and safety status.
    Status,
    /// Live trading entry point; always refused in Step 3.
    Live,
    /// Emergency stop for any running session.
    Kill,
}

impl Step3Command {
    /// Every Step 3 command, in index display order.
    pub const ALL: [Self; 6] = [
        Self::Fetch,
        Self::Replay,
        Self::BacktestSummary,
        Self::Status,
        Self::Live,
        Self::Kill,
    ];

    /// Canonical command name as typed on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Replay => "replay",
            Self::BacktestSummary => "backtest-summary",
            Self::Status => "status",
            Self::Live => "live",
            Self::Kill => "kill",
        }
    }

    /// One-line summary shown in the command index.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::Fetch => "Fetch BTCUSDT 15m klines from Binance Spot testnet",
            Self::Replay => "Replay stored candles through the MA crossover",
            Self::BacktestSummary => "Summarise an MA-crossover backtest run",
            Self::Status => "Show session, candle store, and safety status",
            Self::Live => "Live trading (refused: testnet only, no orders)",
            Self::Kill => "Stop any running session immediately",
        }
    }

    /// Whether the command may run in Step 3, and if not, why not.
    #[must_use]
    pub fn availability(self) -> Availability {
        match self {
            Self::Live => Availability::RefusedLive,
            Self::Kill => Availability::SafetyStop,
            Self::Fetch | Self::Replay | Self::BacktestSummary | Self::Status => {
                Availability::Available
            }
        }
    }

    /// Parses a command name or alias, ignoring case and padding.
    ///
    /// Accepts `backtest_summary` and `summary` for `backtest-summary`,
    /// and `stop` for `kill`. Returns `None` for anything else,
    /// including empty input.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "fetch" => Some(Self::Fetch),
            "replay" => Some(Self::Replay),
            "backtest-summary" | "backtest_summary" | "summary" => Some(Self::BacktestSummary),
            "status" => Some(Self::Status),
            "live" => Some(Self::Live),
            "kill" | "stop" => Some(Self::Kill),
            _ => None,
        }
    }
}

/// Whether a Step 3 command may run, for display in help and status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Availability {
    /// The command runs normally within the Step 3 safety rules.
    Available,
    /// The command is refused: live trading is out of scope.
    RefusedLive,
    /// The command is the emergency stop and always runs.
    SafetyStop,
}

impl Availability {
    /// Short human-readable label for this availability state.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "available (testnet only)",
            Self::RefusedLive => "refused (live trading is disabled)",
            Self::SafetyStop => "always available (emergency stop)",
        }
    }

    /// Whether invoking the command performs its normal action.
    #[must_use]
    pub fn is_runnable(self) -> bool {
        matches!(self, Self::Available | Self::SafetyStop)
    }
}

/// One option or flag documented for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HelpOption {
    /// Flag as typed, including leading dashes, such as `--symbol`.
    pub flag: &'static str,
    /// Value placeholder without brackets, or empty for a boolean flag.
    pub value: &'static str,
    /// One-line explanation, including the default where one exists.
    pub description: &'static str,
}

impl HelpOption {
    /// Label shown in help, such as `--symbol <SYMBOL>` or `--force`.
    #[must_use]
    pub fn label(self) -> String {
        if self.value.is_empty() {
            self.flag.to_string()
        } else {
            format!("{} <{}>", self.flag, self.value)
        }
    }
}

/// Complete help content for one Step 3 command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelpTopic {
    /// The command this topic documents.
    pub command: Step3Command,
    /// Longer description paragraph shown under the usage line.
    pub description: &'static str,
    /// Options and flags, in display order.
    pub options: &'static [HelpOption],
    /// Example invocations, shown verbatim.
    pub examples: &'static [&'static str],
    /// Safety and behaviour notes, shown as a bullet list.
    pub notes: &'static [&'static str],
}

impl HelpTopic {
    /// Canonical command name for this topic.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.command.name()
    }

    /// One-line summary for this topic.
    #[must_use]
    pub fn summary(self) -> &'static str {
        self.command.summary()
    }

    /// Usage line for this topic under the given program name.
    #[must_use]
    pub fn usage(self, program: &str) -> String {
        let program = program_or_default(program);
        if self.options.is_empty() {
            format!("{program} {}", self.name())
        } else {
            format!("{program} {} [OPTIONS]", self.name())
        }
    }
}

/// Options documented for `fetch`.
pub const FETCH_OPTIONS: &[HelpOption] = &[
    HelpOption {
        flag: "--symbol",
        value: "SYMBOL",
        description: "Trading pair to fetch [default: BTCUSDT]",
    },
    HelpOption {
        flag: "--timeframe",
        value: "TF",
        description: "Candle timeframe, such as 15m [default: 15m]",
    },
    HelpOption {
        flag: "--limit",
        value: "N",
        description: "Maximum number of candles to request [default: 500]",
    },
    HelpOption {
        flag: "--fixture",
        value: "PATH",
        description: "Read a labelled synthetic testnet-shaped fixture instead",
    },
    HelpOption {
        flag: "--help",
        value: "",
        description: "Show this help text",
    },
];

/// Help topic for `fetch`.
pub const FETCH_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::Fetch,
    description: "Downloads klines (candles) for one symbol and timeframe from \
        Binance Spot testnet and appends them to the local candle store. \
        The Step 3 defaults are BTCUSDT on the 15m timeframe. Fetching is \
        read-only market data: it needs no API key and places no orders.",
    options: FETCH_OPTIONS,
    examples: &[
        "trading-bot fetch",
        "trading-bot fetch --symbol BTCUSDT --timeframe 15m --limit 500",
        "trading-bot fetch --fixture fixtures/btcusdt-15m.json",
    ],
    notes: &[
        "Testnet only: requests go to testnet.binance.vision, never live.",
        "No API keys are read, accepted, or required.",
        "CI never depends on the live network; tests use a synthetic \
         testnet-shaped fixture, labelled as synthetic.",
        "Candles already in the store are not duplicated.",
    ],
};

/// Options documented for `replay`.
pub const REPLAY_OPTIONS: &[HelpOption] = &[
    HelpOption {
        flag: "--symbol",
        value: "SYMBOL",
        description: "Trading pair to replay [default: BTCUSDT]",
    },
    HelpOption {
        flag: "--timeframe",
        value: "TF",
        description: "Candle timeframe to replay [default: 15m]",
    },
    HelpOption {
        flag: "--fast",
        value: "N",
        description: "Fast moving-average period [default: 9]",
    },
    HelpOption {
        flag: "--slow",
        value: "N",
        description: "Slow moving-average period [default: 21]",
    },
    HelpOption {
        flag: "--help",
        value: "",
        description: "Show this help text",
    },
];

/// Help topic for `replay`.
pub const REPLAY_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::Replay,
    description: "Replays stored candles in timestamp order through the \
        MA-crossover strategy (fast 9 / slow 21 by default) and prints \
        each signal as it would have occurred. Replay is deterministic: \
        the same store contents always produce the same signals, and no \
        candle is ever read before its close (no look-ahead).",
    options: REPLAY_OPTIONS,
    examples: &[
        "trading-bot replay",
        "trading-bot replay --symbol BTCUSDT --timeframe 15m",
        "trading-bot replay --fast 9 --slow 21",
    ],
    notes: &[
        "Reads only the local candle store; no network access.",
        "Signals are observations only: no orders are placed.",
        "The fast period must be smaller than the slow period.",
        "Warm-up candles before both averages exist produce no signal.",
    ],
};

/// Options documented for `backtest-summary`.
pub const BACKTEST_SUMMARY_OPTIONS: &[HelpOption] = &[
    HelpOption {
        flag: "--symbol",
        value: "SYMBOL",
        description: "Trading pair that was backtested [default: BTCUSDT]",
    },
    HelpOption {
        flag: "--timeframe",
        value: "TF",
        description: "Candle timeframe that was backtested [default: 15m]",
    },
    HelpOption {
        flag: "--fast",
        value: "N",
        description: "Fast moving-average period [default: 9]",
    },
    HelpOption {
        flag: "--slow",
        value: "N",
        description: "Slow moving-average period [default: 21]",
    },
    HelpOption {
        flag: "--help",
        value: "",
        description: "Show this help text",
    },
];

/// Help topic for `backtest-summary`.
pub const BACKTEST_SUMMARY_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::BacktestSummary,
    description: "Prints the summary of an MA-crossover backtest over stored \
        BTCUSDT 15m candles: candle count, signal count, simulated trades, \
        fees, and slippage. Fees and slippage are always charged in the \
        simulation, and signals only act on candles after they close.",
    options: BACKTEST_SUMMARY_OPTIONS,
    examples: &[
        "trading-bot backtest-summary",
        "trading-bot backtest-summary --fast 9 --slow 21",
    ],
    notes: &[
        "A backtest measures the past (or synthetic fixture data); it is \
         not a promise of future results.",
        "No profit or accuracy claim is made or implied by this output.",
        "Results change with fees, slippage, and the candle range used.",
        "No orders are placed; this command only reports a simulation.",
    ],
};

/// Options documented for `status`.
pub const STATUS_OPTIONS: &[HelpOption] = &[HelpOption {
    flag: "--help",
    value: "",
    description: "Show this help text",
}];

/// Help topic for `status`.
pub const STATUS_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::Status,
    description: "Shows the current session state, how many candles the \
        local store holds per symbol and timeframe, the configured \
        strategy (MA crossover, fast 9 / slow 21), and the safety state: \
        testnet only, no API keys, live trading refused.",
    options: STATUS_OPTIONS,
    examples: &["trading-bot status"],
    notes: &[
        "Read-only: status never starts, stops, or changes a session.",
        "An empty candle store is reported plainly, not as an error.",
    ],
};

/// Options documented for `live`.
pub const LIVE_OPTIONS: &[HelpOption] = &[HelpOption {
    flag: "--help",
    value: "",
    description: "Show this help text",
}];

/// Help topic for `live`.
pub const LIVE_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::Live,
    description: "Live trading is refused in Step 3. This command exists so \
        the refusal is explicit and discoverable: it prints why live mode \
        is disabled and exits without connecting anywhere. Step 3 is \
        Binance Spot testnet only, with no API keys and no orders.",
    options: LIVE_OPTIONS,
    examples: &["trading-bot live"],
    notes: &[
        "Always refused: there is no flag that enables live trading.",
        "No API keys are accepted, so no live account can be reached.",
        "Use fetch, replay, and backtest-summary on testnet data instead.",
    ],
};

/// Options documented for `kill`.
pub const KILL_OPTIONS: &[HelpOption] = &[
    HelpOption {
        flag: "--force",
        value: "",
        description: "Skip the confirmation prompt and stop immediately",
    },
    HelpOption {
        flag: "--help",
        value: "",
        description: "Show this help text",
    },
];

/// Help topic for `kill`.
pub const KILL_TOPIC: HelpTopic = HelpTopic {
    command: Step3Command::Kill,
    description: "Emergency stop: halts any running fetch, replay, or \
        session immediately and leaves the candle store consistent. \
        Kill is always available, including while another command is \
        running, and it never places or cancels orders because Step 3 \
        places no orders at all.",
    options: KILL_OPTIONS,
    examples: &["trading-bot kill", "trading-bot kill --force"],
    notes: &[
        "Safe to run when nothing is running; it reports that plainly.",
        "Stored candles are kept; kill stops activity, not data.",
    ],
};

/// Every Step 3 help topic, in index display order.
pub const ALL_TOPICS: [HelpTopic; 6] = [
    FETCH_TOPIC,
    REPLAY_TOPIC,
    BACKTEST_SUMMARY_TOPIC,
    STATUS_TOPIC,
    LIVE_TOPIC,
    KILL_TOPIC,
];

/// Returns the help topic for a command.
#[must_use]
pub fn topic_for(command: Step3Command) -> HelpTopic {
    match command {
        Step3Command::Fetch => FETCH_TOPIC,
        Step3Command::Replay => REPLAY_TOPIC,
        Step3Command::BacktestSummary => BACKTEST_SUMMARY_TOPIC,
        Step3Command::Status => STATUS_TOPIC,
        Step3Command::Live => LIVE_TOPIC,
        Step3Command::Kill => KILL_TOPIC,
    }
}

/// Returns the help topic named by user input, if it names a command.
#[must_use]
pub fn topic_by_name(input: &str) -> Option<HelpTopic> {
    Step3Command::parse(input).map(topic_for)
}

/// Returns the program name to display, with a fallback when blank.
#[must_use]
pub fn program_or_default(program: &str) -> &str {
    let trimmed = program.trim();
    if trimmed.is_empty() {
        DEFAULT_PROGRAM
    } else {
        trimmed
    }
}

/// Wraps text to at most `width` columns per line, word by word.
///
/// Existing newlines and runs of whitespace collapse to single spaces.
/// A width of zero is treated as one column. Empty input yields no
/// lines, and a single word longer than the width is kept whole on its
/// own line rather than being cut mid-word.
#[must_use]
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let needed = current
            .chars()
            .count()
            .saturating_add(1)
            .saturating_add(word.chars().count());
        if current.is_empty() {
            current.push_str(word);
        } else if needed <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Renders the Step 3 command index: safety notice plus all commands.
#[must_use]
pub fn render_index(program: &str) -> String {
    let program = program_or_default(program);
    let mut out = String::new();
    out.push_str(&format!("{program} - Trading Bot Expert (Step 3)\n\n"));
    for line in wrap_text(SAFETY_NOTICE, 76) {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(&format!("\nUSAGE:\n  {program} <command> [OPTIONS]\n\n"));
    out.push_str("COMMANDS:\n");
    let name_width = Step3Command::ALL
        .iter()
        .map(|command| command.name().chars().count())
        .max()
        .unwrap_or(0);
    for command in Step3Command::ALL {
        let padding = name_width.saturating_sub(command.name().chars().count());
        out.push_str(&format!(
            "  {}{}  {}\n",
            command.name(),
            " ".repeat(padding),
            command.summary()
        ));
    }
    out.push_str(&format!(
        "\nRun '{program} <command> --help' for details on one command.\n"
    ));
    out
}

/// Renders the full help page for one topic under a program name.
#[must_use]
pub fn render_topic(topic: HelpTopic, program: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("{} - {}\n\n", topic.name(), topic.summary()));
    out.push_str(&format!("USAGE:\n  {}\n\n", topic.usage(program)));
    out.push_str("DESCRIPTION:\n");
    for line in wrap_text(topic.description, 76) {
        out.push_str(&format!("  {line}\n"));
    }
    if !topic.options.is_empty() {
        out.push_str("\nOPTIONS:\n");
        let label_width = topic
            .options
            .iter()
            .map(|option| option.label().chars().count())
            .max()
            .unwrap_or(0);
        for option in topic.options {
            let label = option.label();
            let padding = label_width.saturating_sub(label.chars().count());
            out.push_str(&format!(
                "  {}{}  {}\n",
                label,
                " ".repeat(padding),
                option.description
            ));
        }
    }
    if !topic.examples.is_empty() {
        out.push_str("\nEXAMPLES:\n");
        for example in topic.examples {
            out.push_str(&format!("  {example}\n"));
        }
    }
    if !topic.notes.is_empty() {
        out.push_str("\nNOTES:\n");
        for note in topic.notes {
            let wrapped = wrap_text(note, 72);
            for (index, line) in wrapped.iter().enumerate() {
                if index == 0 {
                    out.push_str(&format!("  - {line}\n"));
                } else {
                    out.push_str(&format!("    {line}\n"));
                }
            }
        }
    }
    out.push_str(&format!(
        "\nAvailability: {}.\n",
        topic.command.availability().label()
    ));
    out
}

/// Renders the full help page for a command under a program name.
#[must_use]
pub fn render_command_help(command: Step3Command, program: &str) -> String {
    render_topic(topic_for(command), program)
}

/// Renders help for a user-typed name, or `None` if it is unknown.
#[must_use]
pub fn render_help_for_name(input: &str, program: &str) -> Option<String> {
    topic_by_name(input).map(|topic| render_topic(topic, program))
}

/// Suggests command names close to a query, best first.
///
/// A name qualifies when it starts with the query, contains the query,
/// or is within a small edit distance of it. At most `limit` names are
/// returned; an empty query or a zero limit yields none.
#[must_use]
pub fn suggest_commands(query: &str, limit: usize) -> Vec<&'static str> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &'static str)> = Vec::new();
    for command in Step3Command::ALL {
        let name = command.name();
        let score = if name.starts_with(&query) {
            0
        } else if name.contains(&query) {
            1
        } else {
            edit_distance(&query, name).saturating_add(2)
        };
        if score <= 4 {
            scored.push((score, name));
        }
    }
    scored.sort();
    scored
        .into_iter()
        .take(limit)
        .map(|(_, name)| name)
        .collect()
}

/// Levenshtein edit distance between two strings, by character.
///
/// Runs in quadratic time on the input lengths, which is fine for
/// command names; empty inputs return the other string's length.
#[must_use]
pub fn edit_distance(left: &str, right: &str) -> usize {
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right_chars.len()).collect();
    let mut current: Vec<usize> = vec![0; right_chars.len().saturating_add(1)];
    for (i, left_char) in left_chars.iter().enumerate() {
        current[0] = i.saturating_add(1);
        for (j, right_char) in right_chars.iter().enumerate() {
            let substitution = if left_char == right_char {
                previous[j]
            } else {
                previous[j].saturating_add(1)
            };
            let deletion = previous[j.saturating_add(1)].saturating_add(1);
            let insertion = current[j].saturating_add(1);
            current[j.saturating_add(1)] = substitution.min(deletion).min(insertion);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right_chars.len()]
}

/// Renders the response for an unknown or missing command name.
///
/// Known names render their help page; unknown names get a plain
/// error, close-match suggestions when any exist, and the index.
/// Empty input is treated as "no command given", never a panic.
#[must_use]
pub fn render_unknown_help(input: &str, program: &str) -> String {
    if let Some(help) = render_help_for_name(input, program) {
        return help;
    }
    let query = input.trim();
    let mut out = String::new();
    if query.is_empty() {
        out.push_str("No command given.\n\n");
    } else {
        out.push_str(&format!("Unknown command: {query}\n\n"));
        let suggestions = suggest_commands(query, 3);
        if !suggestions.is_empty() {
            out.push_str(&format!("Did you mean: {}?\n\n", suggestions.join(", ")));
        }
    }
    out.push_str(&render_index(program));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_commands_have_topics_in_order() {
        assert_eq!(Step3Command::ALL.len(), 6);
        assert_eq!(ALL_TOPICS.len(), 6);
        for (command, topic) in Step3Command::ALL.iter().zip(ALL_TOPICS.iter()) {
            assert_eq!(topic.command, *command);
            assert_eq!(topic_for(*command), *topic);
            assert!(!topic.description.is_empty());
            assert!(!topic.options.is_empty());
            assert!(!topic.examples.is_empty());
            assert!(!topic.notes.is_empty());
        }
        let names: Vec<&str> = Step3Command::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(
            names,
            vec![
                "fetch",
                "replay",
                "backtest-summary",
                "status",
                "live",
                "kill"
            ]
        );
    }

    #[test]
    fn parses_names_aliases_and_rejects_junk() {
        assert_eq!(Step3Command::parse(" fetch "), Some(Step3Command::Fetch));
        assert_eq!(Step3Command::parse("REPLAY"), Some(Step3Command::Replay));
        assert_eq!(
            Step3Command::parse("backtest_summary"),
            Some(Step3Command::BacktestSummary)
        );
        assert_eq!(
            Step3Command::parse("summary"),
            Some(Step3Command::BacktestSummary)
        );
        assert_eq!(Step3Command::parse("stop"), Some(Step3Command::Kill));
        assert_eq!(Step3Command::parse(""), None);
        assert_eq!(Step3Command::parse("   "), None);
        assert_eq!(Step3Command::parse("buy"), None);
        assert!(topic_by_name("nope").is_none());
    }

    #[test]
    fn fetch_help_states_testnet_defaults_and_no_keys() {
        let text = render_command_help(Step3Command::Fetch, "trading-bot");
        assert!(text.starts_with("fetch - "));
        assert!(text.contains("USAGE:\n  trading-bot fetch [OPTIONS]\n"));
        assert!(text.contains("testnet.binance.vision"));
        assert!(text.contains("BTCUSDT"));
        assert!(text.contains("15m"));
        assert!(text.contains("No API keys"));
        assert!(text.contains("--symbol <SYMBOL>"));
        assert!(text.contains("synthetic"));
        assert_eq!(DEFAULT_SYMBOL, "BTCUSDT");
        assert_eq!(DEFAULT_TIMEFRAME, "15m");
        assert_eq!(TESTNET_HOST, "testnet.binance.vision");
    }

    #[test]
    fn live_is_refused_and_kill_always_runs() {
        assert_eq!(Step3Command::Live.availability(), Availability::RefusedLive);
        assert!(!Step3Command::Live.availability().is_runnable());
        assert!(Step3Command::Kill.availability().is_runnable());
        assert!(Step3Command::Fetch.availability().is_runnable());

        let live = render_command_help(Step3Command::Live, "");
        assert!(live.contains("refused"));
        assert!(live.contains("no flag that enables live trading"));
        assert!(live.contains("trading-bot live [OPTIONS]"));

        let kill = render_command_help(Step3Command::Kill, "trading-bot");
        assert!(kill.contains("--force"));
        assert!(kill.contains("Emergency stop"));
        assert!(kill.contains("always available"));
    }

    #[test]
    fn replay_and_backtest_help_carry_strategy_and_disclaimer() {
        assert_eq!(DEFAULT_FAST_PERIOD, 9);
        assert_eq!(DEFAULT_SLOW_PERIOD, 21);

        let replay = render_command_help(Step3Command::Replay, "trading-bot");
        assert!(replay.contains("fast 9 / slow 21"));
        assert!(replay.contains("no look-ahead"));
        assert!(replay.contains("no orders are placed"));

        let summary = render_command_help(Step3Command::BacktestSummary, "trading-bot");
        assert!(summary.contains("fees"));
        assert!(summary.contains("slippage"));
        assert!(summary.contains("not a promise of future results"));
        assert!(summary.contains("No profit or accuracy claim"));
    }

    #[test]
    fn index_lists_every_command_with_safety_notice() {
        let index = render_index("trading-bot");
        assert!(index.contains("TESTNET only"));
        assert!(index.contains("No API keys"));
        assert!(index.contains("Live trading is refused"));
        for command in Step3Command::ALL {
            assert!(index.contains(command.name()));
            assert!(index.contains(command.summary()));
        }
        assert!(index.contains("trading-bot <command> --help"));
        assert!(render_index("  ").contains("trading-bot - Trading Bot Expert"));
    }

    #[test]
    fn unknown_input_suggests_and_never_panics() {
        let text = render_unknown_help("fetxh", "trading-bot");
        assert!(text.starts_with("Unknown command: fetxh\n"));
        assert!(text.contains("Did you mean: fetch?"));
        assert!(text.contains("COMMANDS:"));

        let empty = render_unknown_help("", "trading-bot");
        assert!(empty.starts_with("No command given.\n"));
        assert!(empty.contains("COMMANDS:"));

        let known = render_unknown_help("status", "trading-bot");
        assert!(known.starts_with("status - "));
        assert!(render_help_for_name("bogus", "trading-bot").is_none());
        assert_eq!(suggest_commands("kil", 3), vec!["kill"]);
        assert!(suggest_commands("", 3).is_empty());
        assert!(suggest_commands("fetch", 0).is_empty());
    }

    #[test]
    fn wrap_and_edit_distance_handle_edges() {
        assert_eq!(
            wrap_text("alpha beta gamma delta", 11),
            vec!["alpha beta", "gamma delta"]
        );
        assert!(wrap_text("", 10).is_empty());
        assert!(wrap_text("   ", 0).is_empty());
        assert_eq!(wrap_text("abcdefghij", 4), vec!["abcdefghij"]);
        assert_eq!(edit_distance("fetch", "fetch"), 0);
        assert_eq!(edit_distance("fetxh", "fetch"), 1);
        assert_eq!(edit_distance("", "kill"), 4);
        assert_eq!(edit_distance("kill", ""), 4);
        assert_eq!(program_or_default(""), DEFAULT_PROGRAM);
        assert_eq!(program_or_default(" bot "), "bot");
    }
}
