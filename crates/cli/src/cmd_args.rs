//! Flag and option argument parsing helpers.
//!
//! A small, dependency-free parser for command-line arguments. It supports
//! long flags (`--verbose`), long options (`--symbol BTCUSDT` and
//! `--symbol=BTCUSDT`), short flags (`-v`), combined short flags (`-vq`),
//! short options (`-s BTCUSDT`, `-sBTCUSDT`, `-s=BTCUSDT`), the `--`
//! terminator (everything after it is positional), a lone `-` as a
//! positional, and negative numbers such as `-5` as positionals.
//!
//! The parser is market-agnostic and performs no I/O: callers pass the
//! argument list (without the program name) and receive a [`ParsedArgs`]
//! value or a descriptive [`ArgError`]. Repeated options collect all of
//! their values in order, so callers can decide whether duplicates are
//! acceptable for their command.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// An error produced while parsing or reading command-line arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    /// An unrecognised long option, stored without the leading dashes.
    UnknownOption(String),
    /// An unrecognised short option character.
    UnknownShort(char),
    /// An option that requires a value was given none.
    MissingValue(String),
    /// A flag that takes no value was given one via `=value`.
    UnexpectedValue {
        /// The flag name, without leading dashes.
        name: String,
        /// The value that was supplied anyway.
        value: String,
    },
    /// A required flag or option was not supplied.
    MissingRequired(String),
    /// A required positional argument was not supplied.
    MissingPositional(String),
    /// A value could not be converted to the requested type.
    InvalidValue {
        /// The option name, without leading dashes.
        name: String,
        /// The raw value that failed to convert.
        value: String,
        /// Why the conversion failed.
        reason: String,
    },
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArgError::UnknownOption(name) => write!(f, "unknown option: --{name}"),
            ArgError::UnknownShort(ch) => write!(f, "unknown option: -{ch}"),
            ArgError::MissingValue(name) => write!(f, "option --{name} requires a value"),
            ArgError::UnexpectedValue { name, value } => {
                write!(f, "flag --{name} takes no value, got: {value}")
            }
            ArgError::MissingRequired(name) => {
                write!(f, "missing required option: --{name}")
            }
            ArgError::MissingPositional(name) => {
                write!(f, "missing required argument: {name}")
            }
            ArgError::InvalidValue {
                name,
                value,
                reason,
            } => write!(f, "invalid value for --{name}: {value:?} ({reason})"),
        }
    }
}

impl std::error::Error for ArgError {}

/// Specification of one flag or option accepted by an [`ArgParser`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionSpec {
    /// Long name without leading dashes, e.g. `verbose`.
    pub name: String,
    /// Optional single-character short name, e.g. `v` for `-v`.
    pub short: Option<char>,
    /// Whether this option consumes a value (`true`) or is a flag.
    pub takes_value: bool,
    /// Whether parsing fails when this option is absent.
    pub required: bool,
    /// Placeholder shown for the value in help text, e.g. `SYMBOL`.
    pub value_name: Option<String>,
    /// One-line description shown in help text.
    pub help: String,
}

impl OptionSpec {
    /// Creates a boolean flag specification, e.g. `--verbose` / `-v`.
    pub fn flag(name: &str, short: Option<char>, help: &str) -> Self {
        Self {
            name: normalize_name(name),
            short,
            takes_value: false,
            required: false,
            value_name: None,
            help: help.to_string(),
        }
    }

    /// Creates a value-taking option specification, e.g. `--symbol X`.
    pub fn value(name: &str, short: Option<char>, value_name: &str, help: &str) -> Self {
        Self {
            name: normalize_name(name),
            short,
            takes_value: true,
            required: false,
            value_name: Some(value_name.to_string()),
            help: help.to_string(),
        }
    }

    /// Marks this specification as required and returns it.
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Returns the placeholder used for this option's value in help text.
    pub fn placeholder(&self) -> &str {
        self.value_name.as_deref().unwrap_or("VALUE")
    }
}

/// The result of a successful parse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedArgs {
    /// Positional arguments, in the order they appeared.
    pub positionals: Vec<String>,
    /// Names of flags that were present, without leading dashes.
    pub flags: BTreeSet<String>,
    /// Values supplied for each option, in the order they appeared.
    pub options: BTreeMap<String, Vec<String>>,
}

impl ParsedArgs {
    /// Creates an empty result with no flags, options, or positionals.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when the named flag was present.
    pub fn has_flag(&self, name: &str) -> bool {
        self.flags.contains(&normalize_name(name))
    }

    /// Returns the last value supplied for `name`, if any.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.options
            .get(&normalize_name(name))
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    /// Returns every value supplied for `name`, in order.
    pub fn get_all(&self, name: &str) -> &[String] {
        self.options
            .get(&normalize_name(name))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns how many times the named option was supplied.
    pub fn count(&self, name: &str) -> usize {
        self.get_all(name).len()
    }

    /// Returns the positional argument at `index`, if it exists.
    pub fn positional(&self, index: usize) -> Option<&str> {
        self.positionals.get(index).map(String::as_str)
    }

    /// Returns the positional at `index` or a [`ArgError::MissingPositional`]
    /// naming it `label` for the error message.
    pub fn require_positional(&self, index: usize, label: &str) -> Result<&str, ArgError> {
        self.positional(index)
            .ok_or_else(|| ArgError::MissingPositional(label.to_string()))
    }

    /// Parses the last value of `name` as `T`.
    ///
    /// Returns `Ok(None)` when the option was not supplied and
    /// [`ArgError::InvalidValue`] when conversion fails.
    pub fn get_parsed<T>(&self, name: &str) -> Result<Option<T>, ArgError>
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        match self.get(name) {
            None => Ok(None),
            Some(raw) => raw
                .parse::<T>()
                .map(Some)
                .map_err(|err| ArgError::InvalidValue {
                    name: normalize_name(name),
                    value: raw.to_string(),
                    reason: err.to_string(),
                }),
        }
    }

    /// Parses the last value of `name` as a boolean.
    ///
    /// Accepts `true`/`false`, `yes`/`no`, `on`/`off`, and `1`/`0`,
    /// case-insensitively. Returns `Ok(None)` when not supplied.
    pub fn get_bool(&self, name: &str) -> Result<Option<bool>, ArgError> {
        match self.get(name) {
            None => Ok(None),
            Some(raw) => parse_bool_value(raw)
                .map(Some)
                .map_err(|_| ArgError::InvalidValue {
                    name: normalize_name(name),
                    value: raw.to_string(),
                    reason: "expected a boolean".to_string(),
                }),
        }
    }
}

/// A parser configured with the flags and options a command accepts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArgParser {
    /// Program or subcommand name shown in usage text.
    pub program: String,
    /// Short description shown at the top of help text.
    pub about: String,
    /// Accepted flags and options, in declaration order.
    pub specs: Vec<OptionSpec>,
}

impl ArgParser {
    /// Creates a parser for `program` with a short `about` description.
    pub fn new(program: &str, about: &str) -> Self {
        Self {
            program: program.to_string(),
            about: about.to_string(),
            specs: Vec::new(),
        }
    }

    /// Adds a flag or option specification.
    pub fn add(&mut self, spec: OptionSpec) {
        self.specs.push(spec);
    }

    /// Adds a specification and returns the parser, for chaining.
    pub fn with_spec(mut self, spec: OptionSpec) -> Self {
        self.add(spec);
        self
    }

    /// Finds the specification with the given long name, if any.
    pub fn spec_named(&self, name: &str) -> Option<&OptionSpec> {
        let wanted = normalize_name(name);
        self.specs.iter().find(|spec| spec.name == wanted)
    }

    /// Finds the specification with the given short character, if any.
    pub fn spec_short(&self, short: char) -> Option<&OptionSpec> {
        self.specs.iter().find(|spec| spec.short == Some(short))
    }

    /// Returns a one-line usage string.
    pub fn usage(&self) -> String {
        if self.program.is_empty() {
            "Usage: [OPTIONS] [ARGS]".to_string()
        } else {
            format!("Usage: {} [OPTIONS] [ARGS]", self.program)
        }
    }

    /// Returns full help text: usage, description, and one line per option.
    pub fn help_text(&self) -> String {
        let mut out = self.usage();
        if !self.about.is_empty() {
            out.push_str("\n\n");
            out.push_str(&self.about);
        }
        if !self.specs.is_empty() {
            out.push_str("\n\nOptions:");
            for spec in &self.specs {
                out.push('\n');
                out.push_str(&format_spec_line(spec));
            }
        }
        out
    }

    /// Parses `args` (without the program name) against the specifications.
    ///
    /// Unknown options, missing values, values given to flags, and missing
    /// required options are reported as [`ArgError`] values; this method
    /// never panics on empty or malformed input.
    pub fn parse(&self, args: &[String]) -> Result<ParsedArgs, ArgError> {
        let mut parsed = ParsedArgs::new();
        let mut positional_only = false;
        let mut index = 0_usize;
        while index < args.len() {
            let arg = &args[index];
            index = index.saturating_add(1);
            if positional_only {
                parsed.positionals.push(arg.clone());
            } else if arg == "--" {
                positional_only = true;
            } else if let Some(body) = arg.strip_prefix("--") {
                self.parse_long(body, args, &mut index, &mut parsed)?;
            } else if is_short_cluster(arg) {
                self.parse_short(arg, args, &mut index, &mut parsed)?;
            } else {
                parsed.positionals.push(arg.clone());
            }
        }
        self.check_required(&parsed)?;
        Ok(parsed)
    }

    /// Parses arguments from any iterator of string-like items.
    pub fn parse_from<I, S>(&self, args: I) -> Result<ParsedArgs, ArgError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let collected: Vec<String> = args
            .into_iter()
            .map(|item| item.as_ref().to_string())
            .collect();
        self.parse(&collected)
    }

    /// Parses one long option body (without `--`) into `parsed`.
    pub fn parse_long(
        &self,
        body: &str,
        args: &[String],
        index: &mut usize,
        parsed: &mut ParsedArgs,
    ) -> Result<(), ArgError> {
        let (name, inline_value) = split_equals(body);
        let spec = self
            .spec_named(name)
            .ok_or_else(|| ArgError::UnknownOption(name.to_string()))?;
        if spec.takes_value {
            let value = match inline_value {
                Some(value) => value.to_string(),
                None => take_next_value(args, index, &spec.name)?,
            };
            parsed
                .options
                .entry(spec.name.clone())
                .or_default()
                .push(value);
        } else if let Some(value) = inline_value {
            return Err(ArgError::UnexpectedValue {
                name: spec.name.clone(),
                value: value.to_string(),
            });
        } else {
            parsed.flags.insert(spec.name.clone());
        }
        Ok(())
    }

    /// Parses one short-option cluster such as `-vq` into `parsed`.
    pub fn parse_short(
        &self,
        arg: &str,
        args: &[String],
        index: &mut usize,
        parsed: &mut ParsedArgs,
    ) -> Result<(), ArgError> {
        let body = &arg[1..];
        for (offset, ch) in body.char_indices() {
            let spec = self.spec_short(ch).ok_or(ArgError::UnknownShort(ch))?;
            if spec.takes_value {
                let rest = &body[offset + ch.len_utf8()..];
                let rest = rest.strip_prefix('=').unwrap_or(rest);
                let value = if rest.is_empty() {
                    take_next_value(args, index, &spec.name)?
                } else {
                    rest.to_string()
                };
                parsed
                    .options
                    .entry(spec.name.clone())
                    .or_default()
                    .push(value);
                break;
            }
            parsed.flags.insert(spec.name.clone());
        }
        Ok(())
    }

    /// Checks that every required option is present in `parsed`.
    pub fn check_required(&self, parsed: &ParsedArgs) -> Result<(), ArgError> {
        for spec in &self.specs {
            if !spec.required {
                continue;
            }
            let present = if spec.takes_value {
                parsed.count(&spec.name) > 0
            } else {
                parsed.has_flag(&spec.name)
            };
            if !present {
                return Err(ArgError::MissingRequired(spec.name.clone()));
            }
        }
        Ok(())
    }
}

/// Strips leading dashes from an option name, e.g. `--verbose` to `verbose`.
pub fn normalize_name(name: &str) -> String {
    name.trim_start_matches('-').to_string()
}

/// Returns `true` when `arg` looks like a flag or option rather than a
/// positional. A lone `-` and negative numbers such as `-5` return `false`.
pub fn is_flag_like(arg: &str) -> bool {
    (arg.starts_with("--") && arg.len() > 2) || is_short_cluster(arg)
}

/// Returns `true` when `args` contains `--help` or `-h` before any `--`.
pub fn is_help_requested(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            return false;
        }
        if arg == "--help" || arg == "-h" {
            return true;
        }
    }
    false
}

/// Splits `name=value` into its parts; without `=`, the value is `None`.
pub fn split_equals(body: &str) -> (&str, Option<&str>) {
    match body.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (body, None),
    }
}

/// Parses a boolean from common spellings, case-insensitively.
///
/// Accepts `true`/`false`, `yes`/`no`, `on`/`off`, and `1`/`0`.
pub fn parse_bool_value(raw: &str) -> Result<bool, ArgError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Ok(true),
        "false" | "no" | "off" | "0" => Ok(false),
        _ => Err(ArgError::InvalidValue {
            name: String::new(),
            value: raw.to_string(),
            reason: "expected a boolean".to_string(),
        }),
    }
}

/// Returns `true` when `arg` is a short-option cluster such as `-vq`.
pub fn is_short_cluster(arg: &str) -> bool {
    let mut chars = arg.chars();
    if chars.next() != Some('-') {
        return false;
    }
    match chars.next() {
        Some(ch) => ch != '-' && !ch.is_ascii_digit(),
        None => false,
    }
}

/// Consumes the next argument as an option value, advancing `index`.
pub fn take_next_value(args: &[String], index: &mut usize, name: &str) -> Result<String, ArgError> {
    let value = args
        .get(*index)
        .ok_or_else(|| ArgError::MissingValue(name.to_string()))?;
    *index = index.saturating_add(1);
    Ok(value.clone())
}

/// Formats one option specification as a help-text line.
pub fn format_spec_line(spec: &OptionSpec) -> String {
    let mut left = match spec.short {
        Some(short) => format!("  -{short}, --{}", spec.name),
        None => format!("      --{}", spec.name),
    };
    if spec.takes_value {
        left.push_str(&format!(" <{}>", spec.placeholder()));
    }
    if spec.required {
        left.push_str(" (required)");
    }
    if spec.help.is_empty() {
        left
    } else {
        format!("{left:<32} {}", spec.help)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser() -> ArgParser {
        ArgParser::new("tbe", "Trading Bot Expert")
            .with_spec(OptionSpec::flag("verbose", Some('v'), "Verbose output"))
            .with_spec(OptionSpec::flag("quiet", Some('q'), "Quiet output"))
            .with_spec(OptionSpec::value(
                "symbol",
                Some('s'),
                "SYMBOL",
                "Trading symbol",
            ))
            .with_spec(OptionSpec::value("limit", None, "N", "Result limit"))
    }

    fn owned(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parses_long_short_and_combined_forms() {
        let parsed = parser()
            .parse(&owned(&["-vq", "--symbol=BTCUSDT", "--limit", "10", "run"]))
            .expect("parse should succeed");
        assert!(parsed.has_flag("verbose"));
        assert!(parsed.has_flag("--quiet"));
        assert_eq!(parsed.get("symbol"), Some("BTCUSDT"));
        assert_eq!(parsed.get("limit"), Some("10"));
        assert_eq!(parsed.positional(0), Some("run"));
        assert_eq!(parsed.get_parsed::<u32>("limit"), Ok(Some(10)));

        let attached = parser()
            .parse(&owned(&["-sETHUSDT"]))
            .expect("attached short value should parse");
        assert_eq!(attached.get("symbol"), Some("ETHUSDT"));
    }

    #[test]
    fn terminator_lone_dash_and_negative_numbers_are_positional() {
        let parsed = parser()
            .parse(&owned(&["-5", "-", "--", "--verbose"]))
            .expect("parse should succeed");
        assert_eq!(parsed.positionals, owned(&["-5", "-", "--verbose"]));
        assert!(!parsed.has_flag("verbose"));
        assert!(is_flag_like("--verbose"));
        assert!(!is_flag_like("-5"));
        assert!(!is_help_requested(&owned(&["--", "--help"])));
        assert!(is_help_requested(&owned(&["--help"])));
    }

    #[test]
    fn repeated_options_collect_and_last_wins_for_get() {
        let parsed = parser()
            .parse(&owned(&["--symbol", "BTCUSDT", "-s", "ETHUSDT"]))
            .expect("parse should succeed");
        assert_eq!(parsed.count("symbol"), 2);
        assert_eq!(parsed.get_all("symbol"), owned(&["BTCUSDT", "ETHUSDT"]));
        assert_eq!(parsed.get("symbol"), Some("ETHUSDT"));
        assert_eq!(parsed.get("missing"), None);
        assert_eq!(
            parsed.require_positional(0, "COMMAND"),
            Err(ArgError::MissingPositional("COMMAND".to_string()))
        );
    }

    #[test]
    fn errors_cover_unknown_missing_unexpected_and_required() {
        let p = parser();
        assert_eq!(
            p.parse(&owned(&["--nope"])),
            Err(ArgError::UnknownOption("nope".to_string()))
        );
        assert_eq!(p.parse(&owned(&["-z"])), Err(ArgError::UnknownShort('z')));
        assert_eq!(
            p.parse(&owned(&["--symbol"])),
            Err(ArgError::MissingValue("symbol".to_string()))
        );
        assert_eq!(
            p.parse(&owned(&["--verbose=yes"])),
            Err(ArgError::UnexpectedValue {
                name: "verbose".to_string(),
                value: "yes".to_string(),
            })
        );
        let required = ArgParser::new("tbe", "")
            .with_spec(OptionSpec::value("symbol", None, "SYMBOL", "").required());
        assert_eq!(
            required.parse(&[]),
            Err(ArgError::MissingRequired("symbol".to_string()))
        );
        assert!(required.parse(&owned(&["--symbol", "BTCUSDT"])).is_ok());
    }

    #[test]
    fn empty_input_bool_values_and_help_text() {
        let parsed = parser().parse(&[]).expect("empty input should parse");
        assert_eq!(parsed, ParsedArgs::new());
        assert_eq!(parse_bool_value("YES"), Ok(true));
        assert_eq!(parse_bool_value("off"), Ok(false));
        assert!(parse_bool_value("maybe").is_err());

        let help = parser().help_text();
        assert!(help.contains("Usage: tbe [OPTIONS] [ARGS]"));
        assert!(help.contains("--symbol <SYMBOL>"));
        assert!(help.contains("-v, --verbose"));
    }
}
