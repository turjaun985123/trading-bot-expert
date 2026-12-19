//! Yes/no confirmation input parsing for interactive CLI prompts.
//!
//! This module is deliberately self-contained: it uses only the standard
//! library, performs no I/O, and never reads from a terminal itself. Callers
//! print a rendered prompt, read one line however they like, and hand the raw
//! line to a parser here. That split keeps the parsing rules unit-testable and
//! reusable from both a CLI and a GUI confirmation dialog.
//!
//! Two acceptance levels are provided:
//!
//! * **Lenient** parsing ([`parse_yes_no`]) accepts common spellings such as
//!   `y`, `yes`, `yeah`, `ok`, `n`, `no`, and `cancel`.
//! * **Strict** parsing ([`parse_strict`]) accepts only `y`, `yes`, `n`, and
//!   `no`. Prefer strict mode before consequential actions, where an
//!   accidental `ok` should not count as consent.
//!
//! Empty input is never guessed at silently: it resolves to the caller's
//! [`DefaultChoice`], and when that is [`DefaultChoice::None`] it is an
//! error, so the caller can re-prompt. Parsing is case-insensitive and
//! ignores surrounding whitespace, surrounding quotes, and trailing
//! `.`, `!`, or `?` punctuation.

use std::fmt;

/// Tokens accepted as an affirmative answer by lenient parsing.
pub const YES_TOKENS: &[&str] = &[
    "y",
    "yes",
    "yeah",
    "yep",
    "yup",
    "sure",
    "ok",
    "okay",
    "true",
    "t",
    "1",
    "confirm",
    "proceed",
    "continue",
    "yes please",
];

/// Tokens accepted as a negative answer by lenient parsing.
pub const NO_TOKENS: &[&str] = &[
    "n",
    "no",
    "nope",
    "nah",
    "false",
    "f",
    "0",
    "cancel",
    "abort",
    "quit",
    "stop",
    "no thanks",
    "no thank you",
];

/// Tokens accepted as an affirmative answer by strict parsing.
pub const STRICT_YES_TOKENS: &[&str] = &["y", "yes"];

/// Tokens accepted as a negative answer by strict parsing.
pub const STRICT_NO_TOKENS: &[&str] = &["n", "no"];

/// What an empty answer (just pressing Enter) means for a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DefaultChoice {
    /// Empty input counts as yes. Use only for harmless, reversible actions.
    Yes,
    /// Empty input counts as no. The safe default for consequential actions.
    No,
    /// Empty input is an error; the user must answer explicitly.
    #[default]
    None,
}

impl DefaultChoice {
    /// Returns the boolean an empty answer resolves to, if any.
    #[must_use]
    pub fn as_bool(self) -> Option<bool> {
        match self {
            Self::Yes => Some(true),
            Self::No => Some(false),
            Self::None => None,
        }
    }

    /// Returns the confirmation an empty answer resolves to, if any.
    #[must_use]
    pub fn as_confirmation(self) -> Option<Confirmation> {
        self.as_bool().map(Confirmation::from_bool)
    }

    /// Returns the bracketed hint shown after a prompt, e.g. `[y/N]`.
    ///
    /// The capital letter marks the choice taken on empty input.
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Yes => "[Y/n]",
            Self::No => "[y/N]",
            Self::None => "[y/n]",
        }
    }

    /// Returns a short human-readable label for this default.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::None => "none",
        }
    }
}

impl fmt::Display for DefaultChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A parsed yes/no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Confirmation {
    /// The user agreed.
    Yes,
    /// The user declined.
    No,
}

impl Confirmation {
    /// Builds a confirmation from a boolean (`true` is yes).
    #[must_use]
    pub fn from_bool(value: bool) -> Self {
        if value {
            Self::Yes
        } else {
            Self::No
        }
    }

    /// Returns `true` when the user agreed.
    #[must_use]
    pub fn is_yes(self) -> bool {
        matches!(self, Self::Yes)
    }

    /// Returns `true` when the user declined.
    #[must_use]
    pub fn is_no(self) -> bool {
        matches!(self, Self::No)
    }

    /// Returns the answer as a boolean (`true` for yes).
    #[must_use]
    pub fn as_bool(self) -> bool {
        self.is_yes()
    }

    /// Returns the opposite answer.
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
        }
    }

    /// Returns a short human-readable label for this answer.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
        }
    }
}

impl fmt::Display for Confirmation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Why a confirmation line could not be accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmError {
    /// The input was empty and the prompt has no default choice.
    Empty,
    /// The input was not a recognised yes/no token. Holds the normalised
    /// input so the caller can echo it back in a re-prompt message.
    Unrecognized(String),
    /// The caller allowed only this many attempts and all were used up.
    TooManyAttempts {
        /// The maximum number of attempts that was allowed.
        max_attempts: u32,
    },
}

impl fmt::Display for ConfirmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no answer given; please enter yes or no"),
            Self::Unrecognized(input) => {
                write!(f, "unrecognised answer {input:?}; please enter yes or no")
            }
            Self::TooManyAttempts { max_attempts } => {
                write!(f, "too many invalid answers (limit {max_attempts})")
            }
        }
    }
}

impl std::error::Error for ConfirmError {}

/// Normalises raw input before token matching.
///
/// Trims surrounding whitespace and quotes, lower-cases ASCII letters,
/// collapses runs of internal whitespace to single spaces, and strips
/// trailing `.`, `!`, and `?` punctuation. Empty or whitespace-only input
/// normalises to an empty string.
#[must_use]
pub fn normalize_input(input: &str) -> String {
    let unquoted = input.trim().trim_matches(['"', '\'']).trim();
    let lowered = unquoted.to_ascii_lowercase();
    let unpunctuated = lowered.trim_end_matches(['.', '!', '?']).trim_end();
    unpunctuated
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns `true` when `input` is a recognised affirmative token.
///
/// Uses the lenient token set; empty and unrecognised input return `false`.
#[must_use]
pub fn is_affirmative(input: &str) -> bool {
    parse_yes_no(input) == Some(Confirmation::Yes)
}

/// Returns `true` when `input` is a recognised negative token.
///
/// Uses the lenient token set; empty and unrecognised input return `false`.
#[must_use]
pub fn is_negative(input: &str) -> bool {
    parse_yes_no(input) == Some(Confirmation::No)
}

/// Parses a yes/no answer with the lenient token set.
///
/// Returns `None` for empty or unrecognised input; no default is applied.
#[must_use]
pub fn parse_yes_no(input: &str) -> Option<Confirmation> {
    parse_tokens(input, YES_TOKENS, NO_TOKENS)
}

/// Parses a yes/no answer accepting only `y`, `yes`, `n`, and `no`.
///
/// Returns `None` for empty or unrecognised input; no default is applied.
#[must_use]
pub fn parse_strict(input: &str) -> Option<Confirmation> {
    parse_tokens(input, STRICT_YES_TOKENS, STRICT_NO_TOKENS)
}

/// Parses `input` against explicit yes/no token lists.
///
/// Tokens are compared against the normalised input, so list entries should
/// already be lower-case and free of surrounding punctuation. Empty input
/// always returns `None`, even if an empty string appears in a list.
#[must_use]
pub fn parse_tokens(input: &str, yes_tokens: &[&str], no_tokens: &[&str]) -> Option<Confirmation> {
    let normalized = normalize_input(input);
    if normalized.is_empty() {
        return None;
    }
    if yes_tokens.contains(&normalized.as_str()) {
        Some(Confirmation::Yes)
    } else if no_tokens.contains(&normalized.as_str()) {
        Some(Confirmation::No)
    } else {
        None
    }
}

/// Parses a confirmation line, resolving empty input via `default_choice`.
///
/// Uses the lenient token set. Returns [`ConfirmError::Empty`] when the
/// input is empty and there is no default, and
/// [`ConfirmError::Unrecognized`] for anything that is not a known token.
pub fn parse_confirmation(
    input: &str,
    default_choice: DefaultChoice,
) -> Result<Confirmation, ConfirmError> {
    parse_confirmation_with(input, default_choice, false)
}

/// Like [`parse_confirmation`], but only `y`/`yes`/`n`/`no` are accepted.
pub fn parse_confirmation_strict(
    input: &str,
    default_choice: DefaultChoice,
) -> Result<Confirmation, ConfirmError> {
    parse_confirmation_with(input, default_choice, true)
}

/// Parses a confirmation line, choosing strict or lenient tokens by flag.
pub fn parse_confirmation_with(
    input: &str,
    default_choice: DefaultChoice,
    strict_mode: bool,
) -> Result<Confirmation, ConfirmError> {
    let normalized = normalize_input(input);
    if normalized.is_empty() {
        return default_choice.as_confirmation().ok_or(ConfirmError::Empty);
    }
    let parsed = if strict_mode {
        parse_strict(&normalized)
    } else {
        parse_yes_no(&normalized)
    };
    parsed.ok_or(ConfirmError::Unrecognized(normalized))
}

/// Returns the bracketed hint for a default choice, e.g. `[y/N]`.
#[must_use]
pub fn confirmation_suffix(default_choice: DefaultChoice) -> &'static str {
    default_choice.suffix()
}

/// Renders a prompt line such as `Proceed? [y/N]: ` (note trailing space).
///
/// An empty prompt falls back to `Continue?`. A trailing colon on the prompt
/// is dropped so the suffix and colon are not duplicated.
#[must_use]
pub fn format_prompt(prompt: &str, default_choice: DefaultChoice) -> String {
    let trimmed = prompt.trim().trim_end_matches(':').trim_end();
    let text = if trimmed.is_empty() {
        "Continue?"
    } else {
        trimmed
    };
    format!("{text} {}: ", default_choice.suffix())
}

/// A reusable confirmation prompt: question text, default, and strictness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmPrompt {
    /// The question shown to the user, without the `[y/n]` suffix.
    pub text: String,
    /// What empty input means for this prompt.
    pub default_choice: DefaultChoice,
    /// When `true`, only `y`/`yes`/`n`/`no` are accepted.
    pub strict_mode: bool,
}

impl ConfirmPrompt {
    /// Creates a lenient prompt with no default; an explicit answer is
    /// required. Chain [`ConfirmPrompt::with_default`] or
    /// [`ConfirmPrompt::strict`] to adjust.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            default_choice: DefaultChoice::None,
            strict_mode: false,
        }
    }

    /// Creates a prompt whose empty answer resolves to `default_choice`.
    pub fn with_default(mut self, default_choice: DefaultChoice) -> Self {
        self.default_choice = default_choice;
        self
    }

    /// Restricts this prompt to `y`/`yes`/`n`/`no` answers only.
    pub fn strict(mut self) -> Self {
        self.strict_mode = true;
        self
    }

    /// Allows the full lenient token set for this prompt.
    pub fn lenient(mut self) -> Self {
        self.strict_mode = false;
        self
    }

    /// Renders the full prompt line, e.g. `Delete it? [y/N]: `.
    #[must_use]
    pub fn render(&self) -> String {
        format_prompt(&self.text, self.default_choice)
    }

    /// Parses one raw answer line against this prompt's rules.
    pub fn parse(&self, input: &str) -> Result<Confirmation, ConfirmError> {
        parse_confirmation_with(input, self.default_choice, self.strict_mode)
    }
}

impl Default for ConfirmPrompt {
    fn default() -> Self {
        Self::new("Continue?")
    }
}

/// Counts failed answers so a prompt loop can give up after a limit.
///
/// A `max_attempts` of zero means no attempts are allowed at all, so the
/// tracker starts out exhausted rather than panicking or wrapping around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttemptTracker {
    /// Maximum number of failed attempts permitted.
    pub max_attempts: u32,
    /// Failed attempts recorded so far.
    pub attempts_used: u32,
}

impl AttemptTracker {
    /// Creates a tracker allowing `max_attempts` failed answers.
    #[must_use]
    pub fn new(max_attempts: u32) -> Self {
        Self {
            max_attempts,
            attempts_used: 0,
        }
    }

    /// Returns how many attempts remain before the limit is reached.
    #[must_use]
    pub fn remaining(self) -> u32 {
        self.max_attempts.saturating_sub(self.attempts_used)
    }

    /// Returns `true` when no attempts remain.
    #[must_use]
    pub fn is_exhausted(self) -> bool {
        self.attempts_used >= self.max_attempts
    }

    /// Records one failed attempt and returns `true` if another attempt is
    /// still allowed afterwards. Saturates instead of overflowing.
    pub fn record_failure(&mut self) -> bool {
        self.attempts_used = self.attempts_used.saturating_add(1);
        !self.is_exhausted()
    }

    /// Clears the recorded failures, restoring the full allowance.
    pub fn reset(&mut self) {
        self.attempts_used = 0;
    }

    /// Returns [`ConfirmError::TooManyAttempts`] when the limit is reached.
    pub fn check(self) -> Result<(), ConfirmError> {
        if self.is_exhausted() {
            Err(ConfirmError::TooManyAttempts {
                max_attempts: self.max_attempts,
            })
        } else {
            Ok(())
        }
    }
}

/// A prompt plus its failed-attempt budget, for re-prompt loops.
///
/// Feed each raw line to [`ConfirmSession::parse_attempt`]: a recognised
/// answer succeeds immediately, while empty or unrecognised answers consume
/// one attempt. Once the budget is spent, further calls fail with
/// [`ConfirmError::TooManyAttempts`] without parsing, so a caller can loop
/// `while !session.is_exhausted()` and then treat exhaustion as a decline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmSession {
    /// The prompt being asked.
    pub prompt: ConfirmPrompt,
    /// The failed-attempt budget for this session.
    pub tracker: AttemptTracker,
}

impl ConfirmSession {
    /// Creates a session for `prompt` allowing `max_attempts` bad answers.
    pub fn new(prompt: ConfirmPrompt, max_attempts: u32) -> Self {
        Self {
            prompt,
            tracker: AttemptTracker::new(max_attempts),
        }
    }

    /// Renders the prompt line to show before reading the next answer.
    #[must_use]
    pub fn render(&self) -> String {
        self.prompt.render()
    }

    /// Returns `true` when the failed-attempt budget is spent.
    #[must_use]
    pub fn is_exhausted(&self) -> bool {
        self.tracker.is_exhausted()
    }

    /// Returns how many failed attempts remain.
    #[must_use]
    pub fn remaining_attempts(&self) -> u32 {
        self.tracker.remaining()
    }

    /// Parses one answer line, consuming an attempt when it is invalid.
    ///
    /// The original parse error is returned for the failing line itself;
    /// [`ConfirmError::TooManyAttempts`] is returned only when a further
    /// line is offered after the budget has already been spent.
    pub fn parse_attempt(&mut self, input: &str) -> Result<Confirmation, ConfirmError> {
        self.tracker.check()?;
        match self.prompt.parse(input) {
            Ok(confirmation) => Ok(confirmation),
            Err(error) => {
                self.tracker.record_failure();
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_parsing_accepts_common_spellings() {
        for input in [
            "y",
            "YES",
            " Yes ",
            "yeah",
            "ok!",
            "true",
            "1",
            "yes please",
        ] {
            assert_eq!(parse_yes_no(input), Some(Confirmation::Yes), "{input:?}");
            assert!(is_affirmative(input), "{input:?}");
        }
        for input in [
            "n",
            "NO",
            " No. ",
            "nope",
            "cancel",
            "false",
            "0",
            "no thanks",
        ] {
            assert_eq!(parse_yes_no(input), Some(Confirmation::No), "{input:?}");
            assert!(is_negative(input), "{input:?}");
        }
    }

    #[test]
    fn empty_and_unknown_input_are_not_guessed() {
        assert_eq!(parse_yes_no(""), None);
        assert_eq!(parse_yes_no("   "), None);
        assert_eq!(parse_yes_no("maybe"), None);
        assert_eq!(parse_yes_no("yes no"), None);
        assert!(!is_affirmative(""));
        assert!(!is_negative("perhaps"));
        assert_eq!(
            parse_confirmation("", DefaultChoice::None),
            Err(ConfirmError::Empty)
        );
        assert_eq!(
            parse_confirmation("  Maybe? ", DefaultChoice::No),
            Err(ConfirmError::Unrecognized("maybe".to_string()))
        );
    }

    #[test]
    fn empty_input_resolves_to_the_default_choice() {
        assert_eq!(
            parse_confirmation("", DefaultChoice::Yes),
            Ok(Confirmation::Yes)
        );
        assert_eq!(
            parse_confirmation(" \t ", DefaultChoice::No),
            Ok(Confirmation::No)
        );
        assert_eq!(DefaultChoice::Yes.as_bool(), Some(true));
        assert_eq!(DefaultChoice::No.as_bool(), Some(false));
        assert_eq!(DefaultChoice::None.as_bool(), None);
        assert_eq!(DefaultChoice::default(), DefaultChoice::None);
    }

    #[test]
    fn strict_parsing_rejects_lenient_tokens() {
        assert_eq!(parse_strict("y"), Some(Confirmation::Yes));
        assert_eq!(parse_strict("Yes"), Some(Confirmation::Yes));
        assert_eq!(parse_strict("n"), Some(Confirmation::No));
        assert_eq!(parse_strict("no"), Some(Confirmation::No));
        assert_eq!(parse_strict("yeah"), None);
        assert_eq!(parse_strict("ok"), None);
        assert_eq!(parse_strict("cancel"), None);
        assert_eq!(
            parse_confirmation_strict("ok", DefaultChoice::Yes),
            Err(ConfirmError::Unrecognized("ok".to_string()))
        );
        assert_eq!(
            parse_confirmation_strict("", DefaultChoice::No),
            Ok(Confirmation::No)
        );
    }

    #[test]
    fn normalize_input_cleans_case_quotes_and_punctuation() {
        assert_eq!(normalize_input("  \"YES!\"  "), "yes");
        assert_eq!(normalize_input("'No.'"), "no");
        assert_eq!(normalize_input("yes    please"), "yes please");
        assert_eq!(normalize_input(""), "");
        assert_eq!(normalize_input("?!"), "");
    }

    #[test]
    fn prompt_rendering_shows_the_default() {
        assert_eq!(
            format_prompt("Proceed?", DefaultChoice::No),
            "Proceed? [y/N]: "
        );
        assert_eq!(
            format_prompt("Proceed?", DefaultChoice::Yes),
            "Proceed? [Y/n]: "
        );
        assert_eq!(
            format_prompt("Proceed", DefaultChoice::None),
            "Proceed [y/n]: "
        );
        assert_eq!(format_prompt("", DefaultChoice::No), "Continue? [y/N]: ");
        assert_eq!(
            format_prompt("Proceed:", DefaultChoice::No),
            "Proceed [y/N]: "
        );
        let prompt = ConfirmPrompt::new("Delete it?").with_default(DefaultChoice::No);
        assert_eq!(prompt.render(), "Delete it? [y/N]: ");
        assert_eq!(prompt.parse(""), Ok(Confirmation::No));
        assert_eq!(prompt.parse("yes"), Ok(Confirmation::Yes));
    }

    #[test]
    fn session_counts_failures_until_exhausted() {
        let prompt = ConfirmPrompt::new("Proceed?").strict();
        let mut session = ConfirmSession::new(prompt, 2);
        assert_eq!(session.render(), "Proceed? [y/n]: ");
        assert_eq!(session.remaining_attempts(), 2);
        assert_eq!(
            session.parse_attempt("ok"),
            Err(ConfirmError::Unrecognized("ok".to_string()))
        );
        assert_eq!(session.remaining_attempts(), 1);
        assert!(!session.is_exhausted());
        assert_eq!(session.parse_attempt(""), Err(ConfirmError::Empty));
        assert!(session.is_exhausted());
        assert_eq!(
            session.parse_attempt("yes"),
            Err(ConfirmError::TooManyAttempts { max_attempts: 2 })
        );
    }

    #[test]
    fn tracker_handles_zero_and_saturating_limits() {
        let mut zero = AttemptTracker::new(0);
        assert!(zero.is_exhausted());
        assert_eq!(zero.remaining(), 0);
        assert!(!zero.record_failure());
        assert_eq!(
            zero.check(),
            Err(ConfirmError::TooManyAttempts { max_attempts: 0 })
        );
        zero.reset();
        assert_eq!(zero.attempts_used, 0);

        let mut tracker = AttemptTracker::new(3);
        assert!(tracker.record_failure());
        assert!(tracker.record_failure());
        assert!(!tracker.record_failure());
        assert_eq!(tracker.remaining(), 0);
        tracker.reset();
        assert_eq!(tracker.remaining(), 3);
        assert_eq!(tracker.check(), Ok(()));
    }

    #[test]
    fn confirmation_helpers_are_consistent() {
        assert!(Confirmation::Yes.is_yes());
        assert!(Confirmation::No.is_no());
        assert!(Confirmation::Yes.as_bool());
        assert!(!Confirmation::No.as_bool());
        assert_eq!(Confirmation::from_bool(true), Confirmation::Yes);
        assert_eq!(Confirmation::from_bool(false), Confirmation::No);
        assert_eq!(Confirmation::Yes.opposite(), Confirmation::No);
        assert_eq!(Confirmation::Yes.to_string(), "yes");
        assert_eq!(DefaultChoice::No.to_string(), "no");
        assert_eq!(confirmation_suffix(DefaultChoice::Yes), "[Y/n]");
    }
}
