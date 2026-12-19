//! Text progress bar formatting for the command-line interface.
//!
//! This module is fully self-contained (standard library only) and has no
//! dependency on any other project module, market, or network service. It
//! turns a completion fraction or a `done / total` count pair into a
//! fixed-width textual bar such as `[#####-----]  50.0% (5/10)`, suitable
//! for backtests, data downloads, and other long-running CLI tasks.
//!
//! All entry points are total functions: `NaN`, infinite, negative, and
//! over-100% fractions are clamped, a zero total is treated as 0% (or as
//! complete when work was nevertheless reported), and a zero or absurdly
//! large width never panics or allocates without bound.

/// Default interior width of a progress bar, in terminal cells.
pub const DEFAULT_BAR_WIDTH: usize = 30;

/// Maximum interior width of a progress bar, in terminal cells.
///
/// Larger requested widths are clamped to this value so a stray
/// configuration value cannot produce an unbounded allocation.
pub const MAX_BAR_WIDTH: usize = 200;

/// Maximum label length kept by [`ProgressBar::render_labelled`], in chars.
pub const MAX_LABEL_CHARS: usize = 64;

/// Visual style used to draw the filled and empty portions of a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BarStyle {
    /// Plain ASCII: `#` for filled cells and `-` for empty cells.
    Ascii,
    /// Unicode block elements with eighth-cell partial blocks, giving
    /// smooth sub-cell resolution. Empty cells use `░`.
    #[default]
    Blocks,
    /// Unicode shading: `█` for filled cells and `░` for empty cells,
    /// rounded to whole cells.
    Shade,
}

impl BarStyle {
    /// Returns the character used for a fully filled cell.
    pub fn filled_char(self) -> char {
        match self {
            BarStyle::Ascii => '#',
            BarStyle::Blocks | BarStyle::Shade => '█',
        }
    }

    /// Returns the character used for an empty cell.
    pub fn empty_char(self) -> char {
        match self {
            BarStyle::Ascii => '-',
            BarStyle::Blocks | BarStyle::Shade => '░',
        }
    }

    /// Returns the partial-block character for `eighths` filled eighths of
    /// a cell, or `None` when `eighths` is 0 or at least 8, or when the
    /// style has no partial blocks.
    pub fn partial_char(self, eighths: usize) -> Option<char> {
        if self != BarStyle::Blocks {
            return None;
        }
        match eighths {
            1 => Some('▏'),
            2 => Some('▎'),
            3 => Some('▍'),
            4 => Some('▌'),
            5 => Some('▋'),
            6 => Some('▊'),
            7 => Some('▉'),
            _ => None,
        }
    }
}

/// Clamps an arbitrary fraction into the inclusive range `0.0..=1.0`.
///
/// `NaN` becomes `0.0`, negative values (including negative infinity)
/// become `0.0`, and values above `1.0` (including positive infinity)
/// become `1.0`.
pub fn clamp_fraction(fraction: f64) -> f64 {
    if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    }
}

/// Returns the completion fraction for `done` out of `total`.
///
/// A zero total yields `0.0` when nothing is done and `1.0` when any work
/// was reported, so callers never divide by zero. `done` above `total`
/// yields `1.0`.
pub fn fraction_of(done: u64, total: u64) -> f64 {
    if total == 0 {
        if done == 0 {
            0.0
        } else {
            1.0
        }
    } else if done >= total {
        1.0
    } else {
        done as f64 / total as f64
    }
}

/// Formats a fraction as a right-aligned percentage with one decimal,
/// for example `"  0.0%"`, `" 50.0%"`, or `"100.0%"`.
///
/// The fraction is clamped first, so the result is always in range and
/// always six characters wide, which keeps successive redraws aligned.
pub fn format_percent(fraction: f64) -> String {
    format!("{:5.1}%", clamp_fraction(fraction) * 100.0)
}

/// Formats a count pair as `"(done/total)"`, for example `"(5/10)"`.
pub fn format_counts(done: u64, total: u64) -> String {
    format!("({done}/{total})")
}

/// Estimates the seconds remaining for a task, given elapsed time.
///
/// Returns `None` when no estimate is possible: nothing done yet, a zero
/// total, or a non-finite or non-positive elapsed time. Returns
/// `Some(0.0)` once the task is complete. The estimate assumes a constant
/// rate of progress and makes no promise about actual completion time.
pub fn eta_seconds(done: u64, total: u64, elapsed_seconds: f64) -> Option<f64> {
    if total == 0 || done == 0 {
        return None;
    }
    if !elapsed_seconds.is_finite() || elapsed_seconds <= 0.0 {
        return None;
    }
    if done >= total {
        return Some(0.0);
    }
    let remaining = total - done;
    let eta = elapsed_seconds / done as f64 * remaining as f64;
    if eta.is_finite() {
        Some(eta)
    } else {
        None
    }
}

/// Formats a duration in seconds as `"MM:SS"`, or `"HH:MM:SS"` once it
/// reaches an hour.
///
/// Non-finite and non-positive inputs format as `"00:00"`. Fractional
/// seconds are rounded to the nearest whole second.
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "00:00".to_string();
    }
    // Cap far beyond any plausible CLI task so the cast cannot overflow.
    let total = seconds.min(359_999_999.0).round() as u64;
    let secs = total % 60;
    let minutes = (total / 60) % 60;
    let hours = total / 3600;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

/// Renders just the bracketed bar for `fraction` at `width` cells.
///
/// This is a convenience wrapper around [`ProgressBar`] with no percent
/// or count suffix. The width is clamped to [`MAX_BAR_WIDTH`]; a width of
/// zero renders as `"[]"`.
pub fn render_bar(fraction: f64, width: usize, style: BarStyle) -> String {
    ProgressBar::new(width)
        .with_style(style)
        .with_percent(false)
        .with_counts(false)
        .render_fraction(fraction)
}

/// Configuration for rendering a text progress bar.
///
/// Construct with [`ProgressBar::new`] and refine with the `with_*`
/// builder methods. Rendering itself is pure: it allocates a new string
/// and touches no terminal state, so callers decide how to redraw
/// (for example with a carriage return).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressBar {
    /// Interior width in terminal cells, clamped to [`MAX_BAR_WIDTH`]
    /// at render time.
    pub width: usize,
    /// Visual style of the bar.
    pub style: BarStyle,
    /// Whether to append a percentage suffix.
    pub show_percent: bool,
    /// Whether to append a `(done/total)` suffix when counts are known.
    pub show_counts: bool,
}

impl Default for ProgressBar {
    fn default() -> Self {
        ProgressBar::new(DEFAULT_BAR_WIDTH)
    }
}

impl ProgressBar {
    /// Creates a bar with the given interior width, the default
    /// [`BarStyle::Blocks`] style, and both percent and counts shown.
    pub fn new(width: usize) -> Self {
        ProgressBar {
            width,
            style: BarStyle::default(),
            show_percent: true,
            show_counts: true,
        }
    }

    /// Returns a copy of this bar using `style`.
    pub fn with_style(mut self, style: BarStyle) -> Self {
        self.style = style;
        self
    }

    /// Returns a copy of this bar with a different interior width.
    pub fn with_width(mut self, width: usize) -> Self {
        self.width = width;
        self
    }

    /// Returns a copy of this bar with the percent suffix on or off.
    pub fn with_percent(mut self, show_percent: bool) -> Self {
        self.show_percent = show_percent;
        self
    }

    /// Returns a copy of this bar with the count suffix on or off.
    pub fn with_counts(mut self, show_counts: bool) -> Self {
        self.show_counts = show_counts;
        self
    }

    /// Returns the effective interior width after clamping.
    pub fn effective_width(&self) -> usize {
        self.width.min(MAX_BAR_WIDTH)
    }

    /// Returns how many whole cells are fully filled at `fraction`.
    ///
    /// For [`BarStyle::Blocks`] this counts only complete cells; a
    /// trailing partial cell is not included. For the other styles the
    /// value is rounded to the nearest cell, matching what is drawn.
    pub fn filled_cells(&self, fraction: f64) -> usize {
        let width = self.effective_width();
        let exact = clamp_fraction(fraction) * width as f64;
        let cells = if self.style == BarStyle::Blocks {
            exact.floor()
        } else {
            exact.round()
        };
        (cells as usize).min(width)
    }

    /// Renders the bar for a completion `fraction` in `0.0..=1.0`.
    ///
    /// Out-of-range and `NaN` fractions are clamped. The count suffix is
    /// omitted because no counts are known; use
    /// [`ProgressBar::render_counts`] when they are.
    pub fn render_fraction(&self, fraction: f64) -> String {
        let fraction = clamp_fraction(fraction);
        let mut out = self.render_cells(fraction);
        if self.show_percent {
            out.push(' ');
            out.push_str(&format_percent(fraction));
        }
        out
    }

    /// Renders the bar for `done` out of `total` units of work.
    ///
    /// For example, a width-10 ASCII bar at 5 of 10 renders as
    /// `"[#####-----]  50.0% (5/10)"` with both suffixes enabled.
    pub fn render_counts(&self, done: u64, total: u64) -> String {
        let fraction = fraction_of(done, total);
        let mut out = self.render_cells(fraction);
        if self.show_percent {
            out.push(' ');
            out.push_str(&format_percent(fraction));
        }
        if self.show_counts {
            out.push(' ');
            out.push_str(&format_counts(done, total));
        }
        out
    }

    /// Renders the bar prefixed with a short `label`, for example
    /// `"candles [#####-----]  50.0% (5/10)"`.
    ///
    /// The label is trimmed, embedded tabs and newlines are replaced with
    /// spaces so the output stays on one line, and labels longer than
    /// [`MAX_LABEL_CHARS`] chars are truncated with an ellipsis. An empty
    /// label renders exactly like [`ProgressBar::render_counts`].
    pub fn render_labelled(&self, label: &str, done: u64, total: u64) -> String {
        let cleaned = sanitise_label(label);
        if cleaned.is_empty() {
            self.render_counts(done, total)
        } else {
            format!("{cleaned} {}", self.render_counts(done, total))
        }
    }

    /// Renders an indeterminate bar for tasks whose total is unknown.
    ///
    /// A short filled segment advances by one cell per `tick` and wraps
    /// around, so callers can animate it with a monotonically increasing
    /// counter. No percent or count suffix is added.
    pub fn render_indeterminate(&self, tick: u64) -> String {
        let width = self.effective_width();
        if width == 0 {
            return "[]".to_string();
        }
        let segment = 3_usize.min(width);
        let start = (tick % width as u64) as usize;
        let mut out = String::with_capacity(width + 2);
        out.push('[');
        for cell in 0..width {
            // Distance from the segment start, wrapping around the bar.
            let offset = (cell + width - start) % width;
            if offset < segment {
                out.push(self.style.filled_char());
            } else {
                out.push(self.style.empty_char());
            }
        }
        out.push(']');
        out
    }

    /// Renders only the bracketed cells for an already-clamped fraction.
    pub fn render_cells(&self, fraction: f64) -> String {
        let width = self.effective_width();
        let fraction = clamp_fraction(fraction);
        let mut out = String::with_capacity(width + 2);
        out.push('[');
        if self.style == BarStyle::Blocks {
            self.push_block_cells(&mut out, fraction, width);
        } else {
            let filled = self.filled_cells(fraction);
            for _ in 0..filled {
                out.push(self.style.filled_char());
            }
            for _ in filled..width {
                out.push(self.style.empty_char());
            }
        }
        out.push(']');
        out
    }

    /// Appends block-style cells, including at most one partial cell.
    pub fn push_block_cells(&self, out: &mut String, fraction: f64, width: usize) {
        let exact = clamp_fraction(fraction) * width as f64;
        let mut full = (exact.floor() as usize).min(width);
        let mut eighths = ((exact - full as f64) * 8.0).round() as usize;
        if eighths >= 8 {
            full = full.saturating_add(1).min(width);
            eighths = 0;
        }
        let mut drawn = 0_usize;
        for _ in 0..full {
            out.push(BarStyle::Blocks.filled_char());
            drawn = drawn.saturating_add(1);
        }
        if drawn < width {
            if let Some(partial) = BarStyle::Blocks.partial_char(eighths) {
                out.push(partial);
                drawn = drawn.saturating_add(1);
            }
        }
        while drawn < width {
            out.push(BarStyle::Blocks.empty_char());
            drawn = drawn.saturating_add(1);
        }
    }
}

/// Trims a label, flattens whitespace controls to spaces, and truncates
/// it to [`MAX_LABEL_CHARS`] chars with an ellipsis when needed.
pub fn sanitise_label(label: &str) -> String {
    let flattened: String = label
        .trim()
        .chars()
        .map(|ch| {
            if ch == '\n' || ch == '\r' || ch == '\t' {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let trimmed = flattened.trim();
    if trimmed.chars().count() <= MAX_LABEL_CHARS {
        trimmed.to_string()
    } else {
        let keep = MAX_LABEL_CHARS.saturating_sub(1);
        let head: String = trimmed.chars().take(keep).collect();
        format!("{}…", head.trim_end())
    }
}

/// A running count of completed work, renderable with a [`ProgressBar`].
///
/// `done` is clamped to `total` whenever `total` is non-zero, so the
/// fraction can never exceed 100%. With a zero (unknown) total, `done`
/// still counts completed units, but callers should prefer
/// [`ProgressBar::render_indeterminate`] for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// Total units of work expected; zero means unknown.
    pub total: u64,
    /// Units of work completed so far.
    pub done: u64,
}

impl Progress {
    /// Creates a tracker for `total` units of work with none done.
    pub fn new(total: u64) -> Self {
        Progress { total, done: 0 }
    }

    /// Advances completion by `by` units and returns the new `done`.
    ///
    /// Saturates instead of overflowing and clamps to `total` when the
    /// total is known.
    pub fn advance(&mut self, by: u64) -> u64 {
        self.done = self.done.saturating_add(by);
        self.clamp_done();
        self.done
    }

    /// Sets completion directly to `done`, clamped as in
    /// [`Progress::advance`], and returns the stored value.
    pub fn set_done(&mut self, done: u64) -> u64 {
        self.done = done;
        self.clamp_done();
        self.done
    }

    /// Resets completion to zero, keeping the total.
    pub fn reset(&mut self) {
        self.done = 0;
    }

    /// Returns the completion fraction in `0.0..=1.0`.
    pub fn fraction(&self) -> f64 {
        fraction_of(self.done, self.total)
    }

    /// Returns the completion percentage in `0.0..=100.0`.
    pub fn percent(&self) -> f64 {
        self.fraction() * 100.0
    }

    /// Returns the units of work remaining, saturating at zero.
    pub fn remaining(&self) -> u64 {
        self.total.saturating_sub(self.done)
    }

    /// Returns `true` when a known total has been fully completed.
    pub fn is_complete(&self) -> bool {
        self.total > 0 && self.done >= self.total
    }

    /// Renders the current state with `bar`.
    pub fn render(&self, bar: &ProgressBar) -> String {
        bar.render_counts(self.done, self.total)
    }

    /// Renders the current state with `bar` and a `label` prefix.
    pub fn render_labelled(&self, bar: &ProgressBar, label: &str) -> String {
        bar.render_labelled(label, self.done, self.total)
    }

    /// Clamps `done` to the total when the total is known (non-zero).
    pub fn clamp_done(&mut self) {
        if self.total > 0 && self.done > self.total {
            self.done = self.total;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ascii_bar(width: usize) -> ProgressBar {
        ProgressBar::new(width).with_style(BarStyle::Ascii)
    }

    #[test]
    fn renders_half_full_ascii_bar_with_suffixes() {
        let bar = ascii_bar(10);
        assert_eq!(bar.render_counts(5, 10), "[#####-----]  50.0% (5/10)");
        assert_eq!(bar.render_counts(0, 10), "[----------]   0.0% (0/10)");
        assert_eq!(bar.render_counts(10, 10), "[##########] 100.0% (10/10)");
    }

    #[test]
    fn clamps_out_of_range_and_nan_fractions() {
        assert!((clamp_fraction(f64::NAN) - 0.0).abs() < f64::EPSILON);
        assert!((clamp_fraction(-2.5) - 0.0).abs() < f64::EPSILON);
        assert!((clamp_fraction(1.5) - 1.0).abs() < f64::EPSILON);
        assert!((clamp_fraction(f64::INFINITY) - 1.0).abs() < f64::EPSILON);
        let bar = ascii_bar(4).with_counts(false);
        assert_eq!(bar.render_fraction(f64::NAN), "[----]   0.0%");
        assert_eq!(bar.render_fraction(2.0), "[####] 100.0%");
    }

    #[test]
    fn zero_total_and_zero_width_do_not_panic() {
        assert!((fraction_of(0, 0) - 0.0).abs() < f64::EPSILON);
        assert!((fraction_of(3, 0) - 1.0).abs() < f64::EPSILON);
        assert_eq!(ascii_bar(0).render_counts(0, 0), "[]   0.0% (0/0)");
        assert_eq!(render_bar(0.5, 0, BarStyle::Blocks), "[]");
        assert_eq!(ascii_bar(4).render_indeterminate(7), "[##-#]");
    }

    #[test]
    fn block_style_uses_partial_cells() {
        // 1/16 of 8 cells is exactly half a cell: one '▌', seven empty.
        let rendered = render_bar(1.0 / 16.0, 8, BarStyle::Blocks);
        assert_eq!(rendered, "[▌░░░░░░░]");
        assert_eq!(render_bar(1.0, 4, BarStyle::Blocks), "[████]");
        assert_eq!(render_bar(0.0, 4, BarStyle::Shade), "[░░░░]");
        assert_eq!(render_bar(0.5, 4, BarStyle::Shade), "[██░░]");
    }

    #[test]
    fn width_is_capped_and_suffixes_can_be_disabled() {
        let bar = ascii_bar(usize::MAX).with_percent(false).with_counts(false);
        let rendered = bar.render_fraction(1.0);
        assert_eq!(rendered.chars().count(), MAX_BAR_WIDTH + 2);
        let bare = ascii_bar(6).with_percent(false).with_counts(false);
        assert_eq!(bare.render_counts(3, 6), "[###---]");
        assert_eq!(format_percent(0.25), " 25.0%");
        assert_eq!(format_counts(3, 6), "(3/6)");
    }

    #[test]
    fn labelled_rendering_sanitises_and_truncates() {
        let bar = ascii_bar(4);
        assert_eq!(
            bar.render_labelled("  candles\n", 2, 4),
            "candles [##--]  50.0% (2/4)"
        );
        assert_eq!(bar.render_labelled("   ", 2, 4), bar.render_counts(2, 4));
        let long = "x".repeat(MAX_LABEL_CHARS + 20);
        let cleaned = sanitise_label(&long);
        assert_eq!(cleaned.chars().count(), MAX_LABEL_CHARS);
        assert!(cleaned.ends_with('…'));
    }

    #[test]
    fn progress_tracker_advances_and_clamps() {
        let mut progress = Progress::new(10);
        assert_eq!(progress.advance(4), 4);
        assert_eq!(progress.remaining(), 6);
        assert!(!progress.is_complete());
        assert!((progress.percent() - 40.0).abs() < 1e-9);
        assert_eq!(progress.advance(u64::MAX), 10);
        assert!(progress.is_complete());
        assert_eq!(
            progress.render(&ascii_bar(10)),
            "[##########] 100.0% (10/10)"
        );
        progress.reset();
        assert_eq!(progress.done, 0);
        assert_eq!(progress.set_done(99), 10);
    }

    #[test]
    fn eta_and_duration_formatting() {
        let eta = eta_seconds(25, 100, 10.0).expect("eta should exist");
        assert!((eta - 30.0).abs() < 1e-9);
        assert_eq!(eta_seconds(0, 100, 10.0), None);
        assert_eq!(eta_seconds(50, 0, 10.0), None);
        assert_eq!(eta_seconds(50, 100, f64::NAN), None);
        let done_eta = eta_seconds(100, 100, 10.0).expect("complete eta");
        assert!(done_eta.abs() < f64::EPSILON);
        assert_eq!(format_duration(0.0), "00:00");
        assert_eq!(format_duration(65.0), "01:05");
        assert_eq!(format_duration(3661.0), "01:01:01");
        assert_eq!(format_duration(f64::INFINITY), "00:00");
        assert_eq!(format_duration(-5.0), "00:00");
    }

    #[test]
    fn indeterminate_bar_wraps_and_keeps_width() {
        let bar = ascii_bar(6);
        assert_eq!(bar.render_indeterminate(0), "[###---]");
        assert_eq!(bar.render_indeterminate(6), "[###---]");
        let wrapped = bar.render_indeterminate(5);
        assert_eq!(wrapped.chars().count(), 8);
        assert_eq!(wrapped.matches('#').count(), 3);
    }
}
