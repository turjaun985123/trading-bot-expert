//! Help text builder for CLI commands.
//!
//! This module renders deterministic, terminal-friendly help text from
//! plain command descriptions. It is fully self-contained (standard
//! library only), performs no I/O, and never panics on empty or
//! malformed descriptions: missing names, summaries, and values fall
//! back to readable placeholders, and widths are clamped to a sane
//! range before any layout arithmetic happens.
//!
//! Typical use:
//!
//! ```text
//! let spec = CommandSpec::new("paper", "Run paper trading on testnet")
//!     .with_arg(ArgSpec::option("symbol", "SYMBOL", "Trading pair"))
//!     .with_example("trading-bot paper --symbol BTCUSDT");
//! let text = build_help(&spec, &HelpConfig::default());
//! ```

/// Smallest layout width the builder will honour, in columns.
pub const MIN_WIDTH: usize = 24;

/// Largest layout width the builder will honour, in columns.
pub const MAX_WIDTH: usize = 200;

/// Largest indent the builder will honour, in columns.
pub const MAX_INDENT: usize = 8;

/// What kind of argument a command accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArgKind {
    /// A positional argument, given by position rather than by name.
    Positional,
    /// A named option that takes a value, such as `--symbol BTCUSDT`.
    Option,
    /// A named boolean flag that takes no value, such as `--verbose`.
    Flag,
}

/// One argument accepted by a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgSpec {
    /// Argument name, with or without leading dashes for named arguments.
    pub name: String,
    /// Placeholder shown for an option's value, such as `SYMBOL`.
    pub value_name: Option<String>,
    /// One-line explanation of the argument; may be empty.
    pub help: String,
    /// Whether the argument must be supplied.
    pub required: bool,
    /// Default value shown in help, if any.
    pub default_value: Option<String>,
    /// Whether this is a positional, an option, or a flag.
    pub kind: ArgKind,
}

impl ArgSpec {
    /// Creates a positional argument description.
    #[must_use]
    pub fn positional(name: &str, help: &str) -> Self {
        Self {
            name: name.to_string(),
            value_name: None,
            help: help.to_string(),
            required: false,
            default_value: None,
            kind: ArgKind::Positional,
        }
    }

    /// Creates a named option that takes a value.
    #[must_use]
    pub fn option(name: &str, value_name: &str, help: &str) -> Self {
        Self {
            name: name.to_string(),
            value_name: Some(value_name.to_string()),
            help: help.to_string(),
            required: false,
            default_value: None,
            kind: ArgKind::Option,
        }
    }

    /// Creates a named boolean flag that takes no value.
    #[must_use]
    pub fn flag(name: &str, help: &str) -> Self {
        Self {
            name: name.to_string(),
            value_name: None,
            help: help.to_string(),
            required: false,
            default_value: None,
            kind: ArgKind::Flag,
        }
    }

    /// Marks the argument as required (or not).
    #[must_use]
    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Records the default value shown in help text.
    #[must_use]
    pub fn with_default_value(mut self, default_value: &str) -> Self {
        self.default_value = Some(default_value.to_string());
        self
    }

    /// Sets or replaces the value placeholder for an option.
    #[must_use]
    pub fn with_value_name(mut self, value_name: &str) -> Self {
        self.value_name = Some(value_name.to_string());
        self
    }
}

/// A complete description of one command, sufficient to render its help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// Command name as typed by the user; may be empty for a fallback.
    pub name: String,
    /// Short one-line summary shown next to the name.
    pub summary: String,
    /// Longer description paragraph(s); may be empty.
    pub description: String,
    /// Explicit usage line; generated from the spec when empty.
    pub usage: String,
    /// Alternative names that also invoke this command.
    pub aliases: Vec<String>,
    /// Arguments the command accepts, in display order.
    pub args: Vec<ArgSpec>,
    /// Nested subcommands, in display order unless sorting is enabled.
    pub subcommands: Vec<CommandSpec>,
    /// Example invocations, shown verbatim (wrapped to width).
    pub examples: Vec<String>,
    /// Names of related commands worth pointing at.
    pub see_also: Vec<String>,
}

impl CommandSpec {
    /// Creates a command description with just a name and summary.
    #[must_use]
    pub fn new(name: &str, summary: &str) -> Self {
        Self {
            name: name.to_string(),
            summary: summary.to_string(),
            description: String::new(),
            usage: String::new(),
            aliases: Vec::new(),
            args: Vec::new(),
            subcommands: Vec::new(),
            examples: Vec::new(),
            see_also: Vec::new(),
        }
    }

    /// Sets the longer description text.
    #[must_use]
    pub fn with_description(mut self, description: &str) -> Self {
        self.description = description.to_string();
        self
    }

    /// Sets an explicit usage line instead of the generated one.
    #[must_use]
    pub fn with_usage(mut self, usage: &str) -> Self {
        self.usage = usage.to_string();
        self
    }

    /// Adds one alias for the command.
    #[must_use]
    pub fn with_alias(mut self, alias: &str) -> Self {
        self.aliases.push(alias.to_string());
        self
    }

    /// Adds one argument to the command.
    #[must_use]
    pub fn with_arg(mut self, arg: ArgSpec) -> Self {
        self.args.push(arg);
        self
    }

    /// Adds one nested subcommand.
    #[must_use]
    pub fn with_subcommand(mut self, subcommand: CommandSpec) -> Self {
        self.subcommands.push(subcommand);
        self
    }

    /// Adds one example invocation.
    #[must_use]
    pub fn with_example(mut self, example: &str) -> Self {
        self.examples.push(example.to_string());
        self
    }

    /// Adds one related-command name to the "see also" list.
    #[must_use]
    pub fn with_see_also(mut self, name: &str) -> Self {
        self.see_also.push(name.to_string());
        self
    }
}

/// Layout settings for rendered help text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpConfig {
    /// Target line width in columns, clamped to `MIN_WIDTH..=MAX_WIDTH`.
    pub width: usize,
    /// Indent for section bodies, clamped to `0..=MAX_INDENT`.
    pub indent: usize,
    /// Whether command lists are sorted by name instead of spec order.
    pub sort_commands: bool,
    /// Footer line for the command index; a hint is generated if `None`.
    pub footer: Option<String>,
}

impl Default for HelpConfig {
    fn default() -> Self {
        Self {
            width: 80,
            indent: 2,
            sort_commands: false,
            footer: None,
        }
    }
}

impl HelpConfig {
    /// Creates a configuration with default layout settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the target width, clamped to the supported range.
    #[must_use]
    pub fn with_width(mut self, width: usize) -> Self {
        self.width = width.clamp(MIN_WIDTH, MAX_WIDTH);
        self
    }

    /// Sets the section-body indent, clamped to the supported range.
    #[must_use]
    pub fn with_indent(mut self, indent: usize) -> Self {
        self.indent = indent.min(MAX_INDENT);
        self
    }

    /// Enables or disables alphabetical sorting of command lists.
    #[must_use]
    pub fn with_sort_commands(mut self, sort_commands: bool) -> Self {
        self.sort_commands = sort_commands;
        self
    }

    /// Sets an explicit footer line for the command index.
    #[must_use]
    pub fn with_footer(mut self, footer: &str) -> Self {
        self.footer = Some(footer.to_string());
        self
    }

    /// Returns a copy with width and indent clamped to supported ranges.
    ///
    /// Rendering always goes through this, so even a configuration built
    /// by writing the public fields directly cannot produce a layout
    /// with a zero or overflowing width.
    #[must_use]
    pub fn clamped(&self) -> Self {
        Self {
            width: self.width.clamp(MIN_WIDTH, MAX_WIDTH),
            indent: self.indent.min(MAX_INDENT),
            sort_commands: self.sort_commands,
            footer: self.footer.clone(),
        }
    }
}

/// A help renderer bound to one [`HelpConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HelpTextBuilder {
    /// Layout settings used by every render from this builder.
    pub config: HelpConfig,
}

impl HelpTextBuilder {
    /// Creates a builder with default layout settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a builder with the given layout settings.
    #[must_use]
    pub fn with_config(config: HelpConfig) -> Self {
        Self { config }
    }

    /// Renders the full help page for one command.
    #[must_use]
    pub fn build(&self, spec: &CommandSpec) -> String {
        build_help(spec, &self.config)
    }

    /// Renders an index page listing the given top-level commands.
    #[must_use]
    pub fn build_index(&self, program: &str, summary: &str, specs: &[CommandSpec]) -> String {
        build_command_index(program, summary, specs, &self.config)
    }

    /// Returns the usage line for one command.
    #[must_use]
    pub fn usage_line(&self, spec: &CommandSpec) -> String {
        build_usage_line(spec)
    }
}

/// Returns the display name for a command, with a fallback when empty.
#[must_use]
pub fn display_name(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "command".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Counts the characters (not bytes) in a string, for column layout.
#[must_use]
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// Wraps text to at most `width` columns per line.
///
/// Words are kept whole where possible; a single word longer than the
/// width is hard-broken by characters. Existing newlines start a new
/// paragraph, and a blank line in the input is preserved as one blank
/// output line. Empty or whitespace-only input yields no lines. A
/// width of zero is treated as one column rather than panicking.
#[must_use]
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        let words: Vec<&str> = paragraph.split_whitespace().collect();
        if words.is_empty() {
            if !lines.is_empty() && lines.last().is_some_and(|line| !line.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in words {
            for chunk in break_long_word(word, width) {
                let needed = char_count(&current)
                    .saturating_add(1)
                    .saturating_add(char_count(&chunk));
                if current.is_empty() {
                    current = chunk;
                } else if needed <= width {
                    current.push(' ');
                    current.push_str(&chunk);
                } else {
                    lines.push(std::mem::take(&mut current));
                    current = chunk;
                }
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// Splits one word into chunks of at most `width` characters.
#[must_use]
pub fn break_long_word(word: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if char_count(word) <= width {
        return vec![word.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut chunk = String::new();
    for ch in word.chars() {
        if char_count(&chunk) >= width {
            chunks.push(std::mem::take(&mut chunk));
        }
        chunk.push(ch);
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

/// Prefixes every non-blank line with `indent` spaces.
#[must_use]
pub fn indent_lines(lines: &[String], indent: usize) -> Vec<String> {
    let prefix = " ".repeat(indent);
    lines
        .iter()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect()
}

/// Formats the left-hand label for one argument, such as `--symbol <SYMBOL>`.
#[must_use]
pub fn format_arg_name(arg: &ArgSpec) -> String {
    let raw = arg.name.trim();
    match arg.kind {
        ArgKind::Positional => {
            let name = if raw.is_empty() { "arg" } else { raw };
            let name = name.trim_matches(['<', '>', '[', ']']);
            let name = if name.is_empty() { "arg" } else { name };
            if arg.required {
                format!("<{name}>")
            } else {
                format!("[{name}]")
            }
        }
        ArgKind::Option => format!("{} {}", named_label(raw, "option"), value_label(arg)),
        ArgKind::Flag => named_label(raw, "flag"),
    }
}

/// Builds the dashed label for a named argument, adding dashes if absent.
#[must_use]
pub fn named_label(raw: &str, fallback: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return format!("--{fallback}");
    }
    if raw.starts_with('-') {
        raw.to_string()
    } else if char_count(raw) == 1 {
        format!("-{raw}")
    } else {
        format!("--{raw}")
    }
}

/// Builds the value placeholder for an option, such as `<SYMBOL>`.
#[must_use]
pub fn value_label(arg: &ArgSpec) -> String {
    let value = arg
        .value_name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("VALUE");
    if value.starts_with('<') || value.starts_with('[') {
        value.to_string()
    } else {
        format!("<{value}>")
    }
}

/// Builds the help text for one argument, including required/default notes.
#[must_use]
pub fn format_arg_help(arg: &ArgSpec) -> String {
    let mut parts: Vec<String> = Vec::new();
    let help = arg.help.trim();
    if !help.is_empty() {
        parts.push(help.to_string());
    }
    if arg.required {
        parts.push("(required)".to_string());
    }
    if let Some(default_value) = arg.default_value.as_deref() {
        let default_value = default_value.trim();
        if !default_value.is_empty() {
            parts.push(format!("[default: {default_value}]"));
        }
    }
    parts.join(" ")
}

/// Generates the usage line for a command from its spec.
///
/// An explicit non-empty `usage` in the spec wins. Otherwise the line
/// is the command name followed by `[OPTIONS]` when named arguments
/// exist, each positional in order, and `[COMMAND]` when the command
/// has subcommands.
#[must_use]
pub fn build_usage_line(spec: &CommandSpec) -> String {
    let explicit = spec.usage.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    let mut parts: Vec<String> = vec![display_name(&spec.name)];
    if spec.args.iter().any(|arg| arg.kind != ArgKind::Positional) {
        parts.push("[OPTIONS]".to_string());
    }
    for arg in &spec.args {
        if arg.kind == ArgKind::Positional {
            parts.push(format_arg_name(arg));
        }
    }
    if !spec.subcommands.is_empty() {
        parts.push("[COMMAND]".to_string());
    }
    parts.join(" ")
}

/// Formats `(label, help)` pairs as an aligned two-column block.
///
/// Labels share one column when they fit comfortably; when a label is
/// too wide for the configured width, its help moves to the next line
/// with a deeper indent instead of squeezing the help column. Every
/// returned line is indented by the configured indent and, except for
/// a label that cannot be broken further, fits the configured width.
#[must_use]
pub fn format_entries(entries: &[(String, String)], config: &HelpConfig) -> Vec<String> {
    let config = config.clamped();
    let indent = " ".repeat(config.indent);
    let max_label = entries
        .iter()
        .map(|(label, _)| char_count(label))
        .max()
        .unwrap_or(0);
    let help_column = config.indent.saturating_add(max_label).saturating_add(2);
    let stacked = help_column.saturating_add(10) > config.width;
    let mut lines: Vec<String> = Vec::new();
    for (label, help) in entries {
        let help = help.trim();
        if help.is_empty() {
            let wrapped = wrap_text(label, config.width.saturating_sub(config.indent).max(1));
            lines.extend(indent_lines(&wrapped, config.indent));
            continue;
        }
        if label.trim().is_empty() {
            let body_width = config.width.saturating_sub(config.indent).max(1);
            lines.extend(indent_lines(&wrap_text(help, body_width), config.indent));
            continue;
        }
        if stacked {
            let label_width = config.width.saturating_sub(config.indent).max(1);
            lines.extend(indent_lines(&wrap_text(label, label_width), config.indent));
            let help_indent = config.indent.saturating_add(2);
            let help_width = config.width.saturating_sub(help_indent).max(1);
            lines.extend(indent_lines(&wrap_text(help, help_width), help_indent));
        } else {
            let help_width = config.width.saturating_sub(help_column).max(1);
            let help_lines = wrap_text(help, help_width);
            let label_end = config.indent.saturating_add(char_count(label));
            let padding = help_column.saturating_sub(label_end);
            for (index, help_line) in help_lines.iter().enumerate() {
                if index == 0 {
                    lines.push(format!("{indent}{label}{}{help_line}", " ".repeat(padding)));
                } else {
                    lines.push(format!("{}{help_line}", " ".repeat(help_column)));
                }
            }
        }
    }
    lines
}

/// Orders command references per the config: spec order, or by name.
#[must_use]
pub fn ordered_commands<'a>(specs: &'a [CommandSpec], config: &HelpConfig) -> Vec<&'a CommandSpec> {
    let mut ordered: Vec<&CommandSpec> = specs.iter().collect();
    if config.sort_commands {
        ordered.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
        });
    }
    ordered
}

/// Renders the full help page for one command.
///
/// Sections appear only when they have content, in this order: title,
/// usage, description, aliases, arguments, options, commands,
/// examples, and see-also. The result always ends with a newline.
#[must_use]
pub fn build_help(spec: &CommandSpec, config: &HelpConfig) -> String {
    let config = config.clamped();
    let body_width = config.width.saturating_sub(config.indent).max(1);
    let mut sections: Vec<String> = Vec::new();

    let summary = spec.summary.trim();
    let title = if summary.is_empty() {
        display_name(&spec.name)
    } else {
        format!("{} - {summary}", display_name(&spec.name))
    };
    sections.push(wrap_text(&title, config.width).join("\n"));

    let usage = wrap_text(&build_usage_line(spec), body_width);
    sections.push(section("USAGE", &indent_lines(&usage, config.indent)));

    let description = wrap_text(spec.description.trim(), body_width);
    if !description.is_empty() {
        sections.push(section(
            "DESCRIPTION",
            &indent_lines(&description, config.indent),
        ));
    }

    let aliases: Vec<&str> = spec
        .aliases
        .iter()
        .map(|alias| alias.trim())
        .filter(|alias| !alias.is_empty())
        .collect();
    if !aliases.is_empty() {
        let joined = wrap_text(&aliases.join(", "), body_width);
        sections.push(section("ALIASES", &indent_lines(&joined, config.indent)));
    }

    let positionals: Vec<(String, String)> = spec
        .args
        .iter()
        .filter(|arg| arg.kind == ArgKind::Positional)
        .map(|arg| (format_arg_name(arg), format_arg_help(arg)))
        .collect();
    if !positionals.is_empty() {
        sections.push(section("ARGUMENTS", &format_entries(&positionals, &config)));
    }

    let options: Vec<(String, String)> = spec
        .args
        .iter()
        .filter(|arg| arg.kind != ArgKind::Positional)
        .map(|arg| (format_arg_name(arg), format_arg_help(arg)))
        .collect();
    if !options.is_empty() {
        sections.push(section("OPTIONS", &format_entries(&options, &config)));
    }

    if !spec.subcommands.is_empty() {
        let entries: Vec<(String, String)> = ordered_commands(&spec.subcommands, &config)
            .iter()
            .map(|sub| (display_name(&sub.name), sub.summary.trim().to_string()))
            .collect();
        sections.push(section("COMMANDS", &format_entries(&entries, &config)));
    }

    let examples: Vec<String> = spec
        .examples
        .iter()
        .flat_map(|example| wrap_text(example.trim(), body_width))
        .collect();
    if !examples.is_empty() {
        sections.push(section("EXAMPLES", &indent_lines(&examples, config.indent)));
    }

    let see_also: Vec<&str> = spec
        .see_also
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    if !see_also.is_empty() {
        let joined = wrap_text(&see_also.join(", "), body_width);
        sections.push(section("SEE ALSO", &indent_lines(&joined, config.indent)));
    }

    let mut text = sections.join("\n\n");
    text.push('\n');
    text
}

/// Renders an index page listing the top-level commands of a program.
///
/// With no commands, the page still renders and says so plainly. The
/// footer is the configured footer when set, otherwise a generated
/// hint pointing at per-command help.
#[must_use]
pub fn build_command_index(
    program: &str,
    summary: &str,
    specs: &[CommandSpec],
    config: &HelpConfig,
) -> String {
    let config = config.clamped();
    let program_name = if program.trim().is_empty() {
        "program".to_string()
    } else {
        program.trim().to_string()
    };
    let body_width = config.width.saturating_sub(config.indent).max(1);
    let mut sections: Vec<String> = Vec::new();

    let summary = summary.trim();
    let title = if summary.is_empty() {
        program_name.clone()
    } else {
        format!("{program_name} - {summary}")
    };
    sections.push(wrap_text(&title, config.width).join("\n"));

    let usage = if specs.is_empty() {
        program_name.clone()
    } else {
        format!("{program_name} [COMMAND]")
    };
    let usage_lines = wrap_text(&usage, body_width);
    sections.push(section("USAGE", &indent_lines(&usage_lines, config.indent)));

    if specs.is_empty() {
        let empty = vec!["(no commands available)".to_string()];
        sections.push(section("COMMANDS", &indent_lines(&empty, config.indent)));
    } else {
        let entries: Vec<(String, String)> = ordered_commands(specs, &config)
            .iter()
            .map(|spec| (display_name(&spec.name), spec.summary.trim().to_string()))
            .collect();
        sections.push(section("COMMANDS", &format_entries(&entries, &config)));
    }

    let footer = match config.footer.as_deref() {
        Some(footer) => footer.trim().to_string(),
        None if !specs.is_empty() => {
            format!("Run '{program_name} <command> --help' for more information on a command.")
        }
        None => String::new(),
    };
    if !footer.is_empty() {
        let footer_lines = wrap_text(&footer, config.width);
        sections.push(footer_lines.join("\n"));
    }

    let mut text = sections.join("\n\n");
    text.push('\n');
    text
}

/// Finds a command by exact name or alias, ignoring case and padding.
#[must_use]
pub fn find_command<'a>(specs: &'a [CommandSpec], query: &str) -> Option<&'a CommandSpec> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    specs.iter().find(|spec| {
        spec.name.trim().to_lowercase() == query
            || spec
                .aliases
                .iter()
                .any(|alias| alias.trim().to_lowercase() == query)
    })
}

/// Suggests command names close to a query, for "did you mean" hints.
///
/// Prefix matches on a name or alias come first, then substring
/// matches, each in spec order and without duplicates. At most `limit`
/// names are returned; an empty query or a zero limit yields none.
#[must_use]
pub fn suggest_commands(specs: &[CommandSpec], query: &str, limit: usize) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut suggestions: Vec<String> = Vec::new();
    for prefix_only in [true, false] {
        for spec in specs {
            if suggestions.len() >= limit {
                return suggestions;
            }
            let name = display_name(&spec.name);
            if suggestions
                .iter()
                .any(|seen| seen.to_lowercase() == name.to_lowercase())
            {
                continue;
            }
            let mut candidates =
                std::iter::once(spec.name.as_str()).chain(spec.aliases.iter().map(String::as_str));
            let matches = candidates.any(|candidate| {
                let candidate = candidate.trim().to_lowercase();
                if prefix_only {
                    candidate.starts_with(&query)
                } else {
                    candidate.contains(&query)
                }
            });
            if matches {
                suggestions.push(name);
            }
        }
    }
    suggestions
}

/// Joins a section heading with its already-indented body lines.
#[must_use]
pub fn section(heading: &str, body_lines: &[String]) -> String {
    let mut text = format!("{heading}:");
    for line in body_lines {
        text.push('\n');
        text.push_str(line);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper_spec() -> CommandSpec {
        CommandSpec::new("paper", "Run paper trading on testnet")
            .with_description("Simulates orders against testnet data. No real funds move.")
            .with_alias("sim")
            .with_arg(ArgSpec::positional("strategy", "Strategy name to run").with_required(true))
            .with_arg(
                ArgSpec::option("symbol", "SYMBOL", "Trading pair to watch")
                    .with_default_value("BTCUSDT"),
            )
            .with_arg(ArgSpec::flag("verbose", "Print every simulated fill"))
            .with_example("trading-bot paper momentum --symbol BTCUSDT")
            .with_see_also("backtest")
    }

    #[test]
    fn builds_full_help_page_with_all_sections() {
        let text = build_help(&paper_spec(), &HelpConfig::default());
        assert!(text.starts_with("paper - Run paper trading on testnet\n"));
        assert!(text.contains("USAGE:\n  paper [OPTIONS] <strategy>\n"));
        assert!(text.contains("DESCRIPTION:\n  Simulates orders"));
        assert!(text.contains("ALIASES:\n  sim\n"));
        assert!(text.contains("<strategy>"));
        assert!(text.contains("Strategy name to run (required)"));
        assert!(text.contains("--symbol <SYMBOL>"));
        assert!(text.contains("[default: BTCUSDT]"));
        assert!(text.contains("--verbose"));
        assert!(text.contains("EXAMPLES:\n  trading-bot paper momentum"));
        assert!(text.contains("SEE ALSO:\n  backtest\n"));
        assert!(text.ends_with('\n'));
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn wraps_text_to_width_and_breaks_long_words() {
        let lines = wrap_text("alpha beta gamma delta epsilon", 11);
        assert_eq!(lines, vec!["alpha beta", "gamma delta", "epsilon"]);
        assert!(lines.iter().all(|line| char_count(line) <= 11));

        let broken = wrap_text("abcdefghij", 4);
        assert_eq!(broken, vec!["abcd", "efgh", "ij"]);

        assert!(wrap_text("", 10).is_empty());
        assert!(wrap_text("   \n  ", 10).is_empty());
        assert_eq!(wrap_text("one\n\ntwo", 10), vec!["one", "", "two"]);
        assert_eq!(wrap_text("ab", 0), vec!["a", "b"]);
    }

    #[test]
    fn empty_spec_renders_without_panicking() {
        let spec = CommandSpec::new("", "");
        let text = build_help(&spec, &HelpConfig::default());
        assert!(text.starts_with("command\n"));
        assert!(text.contains("USAGE:\n  command\n"));
        assert!(!text.contains("OPTIONS:"));
        assert_eq!(build_usage_line(&spec), "command");

        let index = build_command_index("", "", &[], &HelpConfig::default());
        assert!(index.contains("program\n"));
        assert!(index.contains("(no commands available)"));
    }

    #[test]
    fn index_lists_commands_and_finds_by_alias() {
        let specs = vec![
            CommandSpec::new("status", "Show session status"),
            paper_spec(),
            CommandSpec::new("backtest", "Replay historical data"),
        ];
        let config = HelpConfig::default().with_sort_commands(true);
        let index = build_command_index("trading-bot", "Testnet trading bot", &specs, &config);
        assert!(index.starts_with("trading-bot - Testnet trading bot\n"));
        assert!(index.contains("USAGE:\n  trading-bot [COMMAND]\n"));
        let backtest_at = index.find("backtest").expect("backtest listed");
        let paper_at = index.find("paper").expect("paper listed");
        let status_at = index.find("status").expect("status listed");
        assert!(backtest_at < paper_at && paper_at < status_at);
        assert!(index.contains("Run 'trading-bot <command> --help'"));

        assert_eq!(
            find_command(&specs, " SIM ").map(|spec| spec.name.as_str()),
            Some("paper")
        );
        assert!(find_command(&specs, "").is_none());
        assert!(find_command(&specs, "nope").is_none());
        assert_eq!(suggest_commands(&specs, "ba", 5), vec!["backtest"]);
        assert_eq!(suggest_commands(&specs, "tat", 5), vec!["status"]);
        assert!(suggest_commands(&specs, "ba", 0).is_empty());
    }

    #[test]
    fn narrow_width_stacks_help_and_stays_in_bounds() {
        let spec = CommandSpec::new("paper", "Run paper trading").with_arg(ArgSpec::option(
            "very-long-option-name",
            "VALUE",
            "An option whose label is far too wide for a narrow terminal",
        ));
        let config = HelpConfig::default().with_width(36);
        let text = build_help(&spec, &config);
        assert!(text.contains("--very-long-option-name <VALUE>"));
        for line in text.lines() {
            assert!(
                char_count(line) <= 36,
                "line exceeds width: {line:?} ({})",
                char_count(line)
            );
        }
    }

    #[test]
    fn config_clamps_and_builder_matches_free_functions() {
        let config = HelpConfig {
            width: 0,
            indent: 99,
            sort_commands: false,
            footer: None,
        };
        let clamped = config.clamped();
        assert_eq!(clamped.width, MIN_WIDTH);
        assert_eq!(clamped.indent, MAX_INDENT);
        assert_eq!(HelpConfig::default().with_width(10_000).width, MAX_WIDTH);

        let builder = HelpTextBuilder::with_config(HelpConfig::default().with_width(60));
        let spec = paper_spec();
        assert_eq!(builder.build(&spec), build_help(&spec, &builder.config));
        assert_eq!(builder.usage_line(&spec), "paper [OPTIONS] <strategy>");

        let explicit =
            CommandSpec::new("kill", "Stop everything").with_usage("trading-bot kill [--force]");
        assert_eq!(build_usage_line(&explicit), "trading-bot kill [--force]");
        assert_eq!(format_arg_name(&ArgSpec::flag("v", "Verbose")), "-v");
        assert_eq!(
            format_arg_name(&ArgSpec::option("", "", "")),
            "--option <VALUE>"
        );
    }
}
