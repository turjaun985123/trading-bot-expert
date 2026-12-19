//! Candle tooltip text formatting for the chart hover overlay.
//!
//! Pure, dependency-free logic: given one OHLCV candle it produces the
//! title and label/value lines a GUI tooltip should show, plus a plain
//! multi-line rendering for simple text widgets. Timestamps are Unix
//! epoch milliseconds; the calendar conversion is done by hand so no
//! date/time crate is needed. Malformed input (non-finite prices,
//! negative volume, extreme timestamps, out-of-range hover indexes)
//! renders as `n/a` or `None` instead of panicking.

/// Text shown wherever a value cannot be formatted.
pub const NOT_AVAILABLE: &str = "n/a";

/// Maximum fractional digits honoured for prices and volumes.
pub const MAX_DECIMALS: u8 = 12;

/// Smallest UTC offset honoured, in minutes (UTC-12:00).
pub const MIN_UTC_OFFSET_MINUTES: i32 = -720;

/// Largest UTC offset honoured, in minutes (UTC+14:00).
pub const MAX_UTC_OFFSET_MINUTES: i32 = 840;

/// Milliseconds in one day.
pub const MILLIS_PER_DAY: i64 = 86_400_000;

/// One OHLCV candle. Prices and volume are plain `f64` values as
/// delivered by the data layer; validity is checked at format time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candle {
    /// Candle open time, Unix epoch milliseconds (UTC).
    pub open_time_ms: i64,
    /// Opening price.
    pub open: f64,
    /// Highest price in the interval.
    pub high: f64,
    /// Lowest price in the interval.
    pub low: f64,
    /// Closing price.
    pub close: f64,
    /// Traded volume in base-asset units.
    pub volume: f64,
}

impl Candle {
    /// Build a candle from its six fields.
    pub fn new(open_time_ms: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Self {
        Self {
            open_time_ms,
            open,
            high,
            low,
            close,
            volume,
        }
    }

    /// Direction implied by open versus close.
    pub fn direction(self) -> CandleDirection {
        direction_of(self.open, self.close)
    }

    /// True when every field is finite, prices are non-negative,
    /// `low <= open/close <= high` holds, and volume is non-negative.
    pub fn is_valid(self) -> bool {
        let prices = [self.open, self.high, self.low, self.close];
        prices
            .iter()
            .all(|price| price.is_finite() && *price >= 0.0)
            && self.volume.is_finite()
            && self.volume >= 0.0
            && self.low <= self.high
            && self.low <= self.open
            && self.open <= self.high
            && self.low <= self.close
            && self.close <= self.high
    }

    /// Close minus open, or `None` when either price is not finite.
    pub fn change(self) -> Option<f64> {
        match (sanitize(self.open), sanitize(self.close)) {
            (Some(open), Some(close)) => sanitize(close - open),
            _ => None,
        }
    }

    /// Percentage change from open to close.
    ///
    /// Returns `None` for non-finite prices or a zero open, where a
    /// percentage would be meaningless.
    pub fn change_percent(self) -> Option<f64> {
        let open = sanitize(self.open)?;
        if open == 0.0 {
            return None;
        }
        let change = self.change()?;
        sanitize(change / open * 100.0)
    }

    /// High minus low, or `None` when either price is not finite.
    pub fn range(self) -> Option<f64> {
        match (sanitize(self.high), sanitize(self.low)) {
            (Some(high), Some(low)) => sanitize(high - low),
            _ => None,
        }
    }

    /// Range as a percentage of the open price.
    pub fn range_percent(self) -> Option<f64> {
        let open = sanitize(self.open)?;
        if open == 0.0 {
            return None;
        }
        let range = self.range()?;
        sanitize(range / open * 100.0)
    }

    /// Typical price `(high + low + close) / 3`, when computable.
    pub fn typical_price(self) -> Option<f64> {
        let high = sanitize(self.high)?;
        let low = sanitize(self.low)?;
        let close = sanitize(self.close)?;
        sanitize((high + low + close) / 3.0)
    }
}

/// Whether a candle closed up, down, or flat versus its open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CandleDirection {
    /// Close above open.
    Up,
    /// Close below open.
    Down,
    /// Close equal to open (or not comparable).
    Flat,
}

impl CandleDirection {
    /// Short human label: `Up`, `Down`, or `Flat`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Flat => "Flat",
        }
    }

    /// Arrow glyph a GUI can tint green/red/grey.
    pub fn arrow(self) -> &'static str {
        match self {
            Self::Up => "\u{25b2}",
            Self::Down => "\u{25bc}",
            Self::Flat => "\u{25ac}",
        }
    }

    /// True only for [`CandleDirection::Up`].
    pub fn is_up(self) -> bool {
        matches!(self, Self::Up)
    }

    /// True only for [`CandleDirection::Down`].
    pub fn is_down(self) -> bool {
        matches!(self, Self::Down)
    }
}

/// Broken-down calendar/clock fields for one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateTimeParts {
    /// Proleptic Gregorian year (may be <= 0 for ancient instants).
    pub year: i64,
    /// Month, 1..=12.
    pub month: u32,
    /// Day of month, 1..=31.
    pub day: u32,
    /// Hour, 0..=23.
    pub hour: u32,
    /// Minute, 0..=59.
    pub minute: u32,
    /// Second, 0..=59.
    pub second: u32,
    /// Millisecond within the second, 0..=999.
    pub millisecond: u32,
    /// Weekday, 0 = Sunday .. 6 = Saturday.
    pub weekday: u32,
}

impl DateTimeParts {
    /// English weekday name, e.g. `Thursday`.
    pub fn weekday_name(self) -> &'static str {
        weekday_name(self.weekday)
    }

    /// `YYYY-MM-DD` date text.
    pub fn date_label(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `HH:MM` clock text.
    pub fn clock_label(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// `HH:MM:SS` clock text.
    pub fn clock_label_with_seconds(self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// Display options for a candle tooltip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooltipConfig {
    /// Symbol shown in the title, e.g. `BTCUSDT`. Empty hides it.
    pub symbol: String,
    /// Timeframe shown in the title, e.g. `15m`. Empty hides it.
    pub timeframe_label: String,
    /// Fractional digits for prices (clamped to [`MAX_DECIMALS`]).
    pub price_decimals: u8,
    /// Fractional digits for volume (clamped to [`MAX_DECIMALS`]).
    pub volume_decimals: u8,
    /// Include the volume line.
    pub show_volume: bool,
    /// Include the change line (absolute and percent).
    pub show_change: bool,
    /// Include the range line (high - low and percent).
    pub show_range: bool,
    /// Include the time label (as title or as its own line).
    pub show_time: bool,
    /// Candle length in minutes; when positive the time label shows
    /// the open-close span, e.g. `09:30-09:45`.
    pub interval_minutes: u32,
    /// Minutes added to UTC for display, clamped to the real-world
    /// offset range.
    pub utc_offset_minutes: i32,
}

impl Default for TooltipConfig {
    fn default() -> Self {
        Self {
            symbol: String::new(),
            timeframe_label: String::new(),
            price_decimals: 2,
            volume_decimals: 2,
            show_volume: true,
            show_change: true,
            show_range: true,
            show_time: true,
            interval_minutes: 15,
            utc_offset_minutes: 0,
        }
    }
}

impl TooltipConfig {
    /// Default configuration: no symbol, 2 decimals, UTC, 15m span.
    pub fn new() -> Self {
        Self::default()
    }

    /// Preset for the Step 3 owner gate: BTCUSDT on the 15m timeframe.
    pub fn btcusdt_15m() -> Self {
        Self {
            symbol: "BTCUSDT".to_owned(),
            timeframe_label: "15m".to_owned(),
            ..Self::default()
        }
    }

    /// Set the title symbol (trimmed) and return the updated config.
    pub fn with_symbol(mut self, symbol: &str) -> Self {
        self.symbol = symbol.trim().to_owned();
        self
    }

    /// Set the title timeframe label (trimmed).
    pub fn with_timeframe_label(mut self, timeframe_label: &str) -> Self {
        self.timeframe_label = timeframe_label.trim().to_owned();
        self
    }

    /// Set the display UTC offset in minutes (clamped when used).
    pub fn with_utc_offset_minutes(mut self, utc_offset_minutes: i32) -> Self {
        self.utc_offset_minutes = utc_offset_minutes;
        self
    }

    /// Set price fractional digits (clamped when used).
    pub fn with_price_decimals(mut self, price_decimals: u8) -> Self {
        self.price_decimals = price_decimals;
        self
    }

    /// Price decimals after clamping to [`MAX_DECIMALS`].
    pub fn effective_price_decimals(&self) -> u8 {
        self.price_decimals.min(MAX_DECIMALS)
    }

    /// Volume decimals after clamping to [`MAX_DECIMALS`].
    pub fn effective_volume_decimals(&self) -> u8 {
        self.volume_decimals.min(MAX_DECIMALS)
    }

    /// UTC offset after clamping to the real-world range.
    pub fn effective_utc_offset_minutes(&self) -> i32 {
        clamp_utc_offset_minutes(self.utc_offset_minutes)
    }
}

/// One label/value row of a tooltip, e.g. `Close` / `67,123.45`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooltipLine {
    /// Row label, e.g. `Open`.
    pub label: String,
    /// Formatted row value.
    pub value: String,
}

impl TooltipLine {
    /// Build a line from label and value text.
    pub fn new(label: &str, value: String) -> Self {
        Self {
            label: label.to_owned(),
            value,
        }
    }

    /// `Label: value` rendering of this row.
    pub fn render(&self) -> String {
        let label = &self.label;
        let value = &self.value;
        format!("{label}: {value}")
    }
}

/// A fully formatted candle tooltip ready for the GUI to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandleTooltip {
    /// Heading line, e.g. `BTCUSDT · 15m` or the time label.
    pub title: String,
    /// Body rows in display order.
    pub lines: Vec<TooltipLine>,
    /// Candle direction, for colouring the tooltip accent.
    pub direction: CandleDirection,
}

impl CandleTooltip {
    /// Number of body rows (title not counted).
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// True when there are no body rows.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Value of the first row with `label`, if present.
    pub fn value_for(&self, label: &str) -> Option<&str> {
        self.lines
            .iter()
            .find(|line| line.label == label)
            .map(|line| line.value.as_str())
    }

    /// Plain multi-line rendering: title, then `Label: value` rows.
    pub fn render(&self) -> String {
        let mut out = self.title.clone();
        for line in &self.lines {
            out.push('\n');
            out.push_str(&line.render());
        }
        out
    }
}

/// `Some(value)` when finite, otherwise `None`. Negative zero is
/// normalised to positive zero so it never renders as `-0.00`.
pub fn sanitize(value: f64) -> Option<f64> {
    if value.is_finite() {
        Some(if value == 0.0 { 0.0 } else { value })
    } else {
        None
    }
}

/// Direction of `close` versus `open`; non-finite input is `Flat`.
pub fn direction_of(open: f64, close: f64) -> CandleDirection {
    match (sanitize(open), sanitize(close)) {
        (Some(open), Some(close)) if close > open => CandleDirection::Up,
        (Some(open), Some(close)) if close < open => CandleDirection::Down,
        _ => CandleDirection::Flat,
    }
}

/// Insert thousands separators into a plain decimal string such as
/// `-1234567.89`, yielding `-1,234,567.89`. Other text is returned
/// unchanged apart from grouping its integer part.
pub fn add_thousands_separators(formatted: &str) -> String {
    let (sign, rest) = match formatted.strip_prefix('-') {
        Some(stripped) => ("-", stripped),
        None => ("", formatted),
    };
    let (integer, fraction) = match rest.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (rest, None),
    };
    if integer.is_empty() || !integer.bytes().all(|byte| byte.is_ascii_digit()) {
        return formatted.to_owned();
    }
    let digits = integer.as_bytes();
    let mut grouped = String::with_capacity(formatted.len() + digits.len() / 3);
    grouped.push_str(sign);
    for (index, digit) in digits.iter().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(char::from(*digit));
    }
    if let Some(fraction) = fraction {
        grouped.push('.');
        grouped.push_str(fraction);
    }
    grouped
}

/// Format a price with grouped thousands, e.g. `67,123.45`.
/// Non-finite values render as [`NOT_AVAILABLE`].
pub fn format_price(value: f64, decimals: u8) -> String {
    match sanitize(value) {
        Some(value) => {
            let decimals = usize::from(decimals.min(MAX_DECIMALS));
            add_thousands_separators(&format!("{value:.decimals$}"))
        }
        None => NOT_AVAILABLE.to_owned(),
    }
}

/// Format a signed price delta, e.g. `+123.45` or `-67.89`.
/// Zero renders without a sign; non-finite as [`NOT_AVAILABLE`].
pub fn format_signed_price(value: f64, decimals: u8) -> String {
    match sanitize(value) {
        Some(value) if value > 0.0 => format!("+{}", format_price(value, decimals)),
        Some(value) => format_price(value, decimals),
        None => NOT_AVAILABLE.to_owned(),
    }
}

/// Format a percentage with an explicit sign, e.g. `+0.18%`.
/// Non-finite values render as [`NOT_AVAILABLE`].
pub fn format_percent(value: f64, decimals: u8) -> String {
    match sanitize(value) {
        Some(value) => {
            let decimals = usize::from(decimals.min(MAX_DECIMALS));
            if value == 0.0 {
                format!("{value:.decimals$}%")
            } else {
                format!("{value:+.decimals$}%")
            }
        }
        None => NOT_AVAILABLE.to_owned(),
    }
}

/// Format an optional percentage, mapping `None` to [`NOT_AVAILABLE`].
pub fn format_optional_percent(value: Option<f64>, decimals: u8) -> String {
    value.map_or_else(
        || NOT_AVAILABLE.to_owned(),
        |percent| format_percent(percent, decimals),
    )
}

/// Format a volume in full with grouped thousands, e.g. `1,234.50`.
/// Negative or non-finite volumes render as [`NOT_AVAILABLE`].
pub fn format_volume(value: f64, decimals: u8) -> String {
    match sanitize(value) {
        Some(value) if value >= 0.0 => format_price(value, decimals),
        _ => NOT_AVAILABLE.to_owned(),
    }
}

/// Format a volume compactly with a K/M/B/T suffix, e.g. `1.23K`,
/// `4.56M`. Values below 1000 use the full grouped form. Negative or
/// non-finite volumes render as [`NOT_AVAILABLE`].
pub fn format_volume_compact(value: f64, decimals: u8) -> String {
    let value = match sanitize(value) {
        Some(value) if value >= 0.0 => value,
        _ => return NOT_AVAILABLE.to_owned(),
    };
    let scales: [(f64, &str); 4] = [
        (1_000_000_000_000.0, "T"),
        (1_000_000_000.0, "B"),
        (1_000_000.0, "M"),
        (1_000.0, "K"),
    ];
    for (scale, suffix) in scales {
        if value >= scale {
            let scaled = value / scale;
            let decimals = usize::from(decimals.min(MAX_DECIMALS));
            return format!("{scaled:.decimals$}{suffix}");
        }
    }
    format_volume(value, decimals)
}

/// Clamp a UTC offset in minutes to the real-world range.
pub fn clamp_utc_offset_minutes(utc_offset_minutes: i32) -> i32 {
    utc_offset_minutes.clamp(MIN_UTC_OFFSET_MINUTES, MAX_UTC_OFFSET_MINUTES)
}

/// Offset suffix text: `UTC`, `UTC+06:00`, or `UTC-05:30`.
pub fn format_offset_label(utc_offset_minutes: i32) -> String {
    let offset = clamp_utc_offset_minutes(utc_offset_minutes);
    if offset == 0 {
        return "UTC".to_owned();
    }
    let sign = if offset > 0 { '+' } else { '-' };
    let magnitude = offset.unsigned_abs();
    let hours = magnitude / 60;
    let minutes = magnitude % 60;
    format!("UTC{sign}{hours:02}:{minutes:02}")
}

/// English weekday name for 0 = Sunday .. 6 = Saturday; any other
/// value wraps into range instead of panicking.
pub fn weekday_name(weekday: u32) -> &'static str {
    const NAMES: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    NAMES[(weekday % 7) as usize]
}

/// Break an epoch-millisecond instant into calendar/clock fields at
/// the given UTC offset. Uses the civil-from-days algorithm, so it
/// is exact for negative timestamps and saturates rather than
/// overflowing on extreme inputs.
pub fn date_time_parts(open_time_ms: i64, utc_offset_minutes: i32) -> DateTimeParts {
    let offset_ms = i64::from(clamp_utc_offset_minutes(utc_offset_minutes)) * 60_000;
    let shifted = open_time_ms.saturating_add(offset_ms);
    let days = shifted.div_euclid(MILLIS_PER_DAY);
    let ms_of_day = shifted.rem_euclid(MILLIS_PER_DAY);

    // Howard Hinnant's civil_from_days, shifted so day 0 is 1970-01-01.
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era.saturating_add(era.saturating_mul(400));
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    if month <= 2 {
        year = year.saturating_add(1);
    }

    DateTimeParts {
        year,
        month: month.clamp(1, 12) as u32,
        day: day.clamp(1, 31) as u32,
        hour: (ms_of_day / 3_600_000) as u32,
        minute: ((ms_of_day % 3_600_000) / 60_000) as u32,
        second: ((ms_of_day % 60_000) / 1_000) as u32,
        millisecond: (ms_of_day % 1_000) as u32,
        // 1970-01-01 was a Thursday (4 when Sunday is 0).
        weekday: days.saturating_add(4).rem_euclid(7) as u32,
    }
}

/// `YYYY-MM-DD` label for an instant at the given UTC offset.
pub fn format_date_label(open_time_ms: i64, utc_offset_minutes: i32) -> String {
    date_time_parts(open_time_ms, utc_offset_minutes).date_label()
}

/// `HH:MM` label for an instant at the given UTC offset.
pub fn format_clock_label(open_time_ms: i64, utc_offset_minutes: i32) -> String {
    date_time_parts(open_time_ms, utc_offset_minutes).clock_label()
}

/// Full time label, e.g. `2024-01-15 09:30 UTC` or with an offset
/// `2024-01-15 15:30 UTC+06:00`.
pub fn format_time_label(open_time_ms: i64, utc_offset_minutes: i32) -> String {
    let parts = date_time_parts(open_time_ms, utc_offset_minutes);
    let date = parts.date_label();
    let clock = parts.clock_label();
    let offset = format_offset_label(utc_offset_minutes);
    format!("{date} {clock} {offset}")
}

/// Time-span label for a candle: `2024-01-15 09:30-09:45 UTC` when
/// the span stays on one date, both dates when it crosses midnight,
/// and the plain [`format_time_label`] when `interval_minutes` is 0.
pub fn format_time_range_label(
    open_time_ms: i64,
    interval_minutes: u32,
    utc_offset_minutes: i32,
) -> String {
    if interval_minutes == 0 {
        return format_time_label(open_time_ms, utc_offset_minutes);
    }
    let span_ms = i64::from(interval_minutes).saturating_mul(60_000);
    let close_time_ms = open_time_ms.saturating_add(span_ms);
    let open_parts = date_time_parts(open_time_ms, utc_offset_minutes);
    let close_parts = date_time_parts(close_time_ms, utc_offset_minutes);
    let offset = format_offset_label(utc_offset_minutes);
    if open_parts.date_label() == close_parts.date_label() {
        let date = open_parts.date_label();
        let open_clock = open_parts.clock_label();
        let close_clock = close_parts.clock_label();
        format!("{date} {open_clock}-{close_clock} {offset}")
    } else {
        let open_label = format_time_label(open_time_ms, utc_offset_minutes);
        let close_date = close_parts.date_label();
        let close_clock = close_parts.clock_label();
        format!("{open_label} to {close_date} {close_clock} {offset}")
    }
}

/// Title text from the configured symbol/timeframe, or `None` when
/// both are empty (the caller then falls back to the time label).
pub fn tooltip_title(config: &TooltipConfig) -> Option<String> {
    let symbol = config.symbol.trim();
    let timeframe = config.timeframe_label.trim();
    match (symbol.is_empty(), timeframe.is_empty()) {
        (false, false) => Some(format!("{symbol} \u{b7} {timeframe}")),
        (false, true) => Some(symbol.to_owned()),
        (true, false) => Some(timeframe.to_owned()),
        (true, true) => None,
    }
}

/// Build the tooltip for one candle under `config`. Never panics:
/// invalid fields render as [`NOT_AVAILABLE`].
pub fn build_tooltip(candle: Candle, config: &TooltipConfig) -> CandleTooltip {
    let price_decimals = config.effective_price_decimals();
    let volume_decimals = config.effective_volume_decimals();
    let offset = config.effective_utc_offset_minutes();
    let time_label = format_time_range_label(candle.open_time_ms, config.interval_minutes, offset);

    let (title, include_time_line) = match tooltip_title(config) {
        Some(title) => (title, config.show_time),
        None if config.show_time => (time_label.clone(), false),
        None => ("Candle".to_owned(), false),
    };

    let mut lines = Vec::with_capacity(8);
    if include_time_line {
        lines.push(TooltipLine::new("Time", time_label));
    }
    lines.push(TooltipLine::new(
        "Open",
        format_price(candle.open, price_decimals),
    ));
    lines.push(TooltipLine::new(
        "High",
        format_price(candle.high, price_decimals),
    ));
    lines.push(TooltipLine::new(
        "Low",
        format_price(candle.low, price_decimals),
    ));
    lines.push(TooltipLine::new(
        "Close",
        format_price(candle.close, price_decimals),
    ));
    if config.show_change {
        let value = match candle.change() {
            Some(change) => {
                let signed = format_signed_price(change, price_decimals);
                let percent = format_optional_percent(candle.change_percent(), 2);
                format!("{signed} ({percent})")
            }
            None => NOT_AVAILABLE.to_owned(),
        };
        lines.push(TooltipLine::new("Change", value));
    }
    if config.show_range {
        let value = match candle.range() {
            Some(range) => {
                let formatted = format_price(range, price_decimals);
                let percent = format_optional_percent(candle.range_percent(), 2);
                format!("{formatted} ({percent})")
            }
            None => NOT_AVAILABLE.to_owned(),
        };
        lines.push(TooltipLine::new("Range", value));
    }
    if config.show_volume {
        lines.push(TooltipLine::new(
            "Volume",
            format_volume_compact(candle.volume, volume_decimals),
        ));
    }

    CandleTooltip {
        title,
        lines,
        direction: candle.direction(),
    }
}

/// Convenience wrapper: the tooltip as one multi-line string.
pub fn format_tooltip_text(candle: Candle, config: &TooltipConfig) -> String {
    build_tooltip(candle, config).render()
}

/// Tooltip for a hovered index into `candles`. Returns `None` when
/// nothing is hovered or the index is out of range.
pub fn tooltip_for_hover(
    candles: &[Candle],
    hover_index: Option<usize>,
    config: &TooltipConfig,
) -> Option<CandleTooltip> {
    let index = hover_index?;
    candles
        .get(index)
        .map(|candle| build_tooltip(*candle, config))
}

/// Index of the candle whose open time is nearest to
/// `target_time_ms` (ties keep the earlier candle), or `None` for an
/// empty slice. Useful for snapping a mouse x-position to a candle.
pub fn nearest_candle_index(candles: &[Candle], target_time_ms: i64) -> Option<usize> {
    let mut best: Option<(usize, u64)> = None;
    for (index, candle) in candles.iter().enumerate() {
        let distance = candle
            .open_time_ms
            .saturating_sub(target_time_ms)
            .unsigned_abs();
        let is_better = match best {
            Some((_, best_distance)) => distance < best_distance,
            None => true,
        };
        if is_better {
            best = Some((index, distance));
        }
    }
    best.map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_candle() -> Candle {
        // 2024-01-15 09:30:00 UTC.
        Candle::new(
            1_705_311_000_000,
            67_000.0,
            67_250.5,
            66_900.25,
            67_123.45,
            1_234.5,
        )
    }

    #[test]
    fn epoch_and_known_dates_convert_correctly() {
        let epoch = date_time_parts(0, 0);
        assert_eq!(epoch.year, 1970);
        assert_eq!(epoch.month, 1);
        assert_eq!(epoch.day, 1);
        assert_eq!(epoch.weekday_name(), "Thursday");
        assert_eq!(format_time_label(0, 0), "1970-01-01 00:00 UTC");
        assert_eq!(
            format_time_label(1_705_311_000_000, 0),
            "2024-01-15 09:30 UTC"
        );
        assert_eq!(format_date_label(1_705_311_000_000, 0), "2024-01-15");
        assert_eq!(format_clock_label(1_705_311_000_000, 0), "09:30");
    }

    #[test]
    fn negative_timestamp_and_offset_roll_over() {
        let before_epoch = date_time_parts(-1, 0);
        assert_eq!(before_epoch.date_label(), "1969-12-31");
        assert_eq!(before_epoch.clock_label_with_seconds(), "23:59:59");
        assert_eq!(before_epoch.millisecond, 999);
        assert_eq!(before_epoch.weekday_name(), "Wednesday");
        // UTC+06:00 shifts 09:30 UTC to 15:30 local.
        assert_eq!(
            format_time_label(1_705_311_000_000, 360),
            "2024-01-15 15:30 UTC+06:00"
        );
        assert_eq!(format_offset_label(-330), "UTC-05:30");
        assert_eq!(format_offset_label(99_999), "UTC+14:00");
        assert_eq!(format_offset_label(-99_999), "UTC-12:00");
    }

    #[test]
    fn time_range_label_spans_interval() {
        assert_eq!(
            format_time_range_label(1_705_311_000_000, 15, 0),
            "2024-01-15 09:30-09:45 UTC"
        );
        assert_eq!(
            format_time_range_label(1_705_311_000_000, 0, 0),
            "2024-01-15 09:30 UTC"
        );
        // 23:50 + 15m crosses midnight, so both dates appear.
        let late = 1_705_311_000_000 + 14 * 3_600_000 + 20 * 60_000;
        assert_eq!(
            format_time_range_label(late, 15, 0),
            "2024-01-15 23:50 UTC to 2024-01-16 00:05 UTC"
        );
    }

    #[test]
    fn price_and_percent_formatting() {
        assert_eq!(format_price(67_123.456, 2), "67,123.46");
        assert_eq!(format_price(1_234_567.0, 0), "1,234,567");
        assert_eq!(format_price(-0.0, 2), "0.00");
        assert_eq!(format_price(f64::NAN, 2), NOT_AVAILABLE);
        assert_eq!(format_price(f64::INFINITY, 2), NOT_AVAILABLE);
        assert_eq!(format_signed_price(123.45, 2), "+123.45");
        assert_eq!(format_signed_price(-67.8, 2), "-67.80");
        assert_eq!(format_signed_price(0.0, 2), "0.00");
        assert_eq!(format_percent(0.184, 2), "+0.18%");
        assert_eq!(format_percent(-1.5, 2), "-1.50%");
        assert_eq!(format_percent(0.0, 2), "0.00%");
        assert_eq!(add_thousands_separators("-1234567.89"), "-1,234,567.89");
        assert_eq!(add_thousands_separators("n/a"), "n/a");
    }

    #[test]
    fn volume_formatting_full_and_compact() {
        assert_eq!(format_volume(1_234.5, 2), "1,234.50");
        assert_eq!(format_volume(-1.0, 2), NOT_AVAILABLE);
        assert_eq!(format_volume_compact(999.5, 2), "999.50");
        assert_eq!(format_volume_compact(1_234.5, 2), "1.23K");
        assert_eq!(format_volume_compact(4_560_000.0, 2), "4.56M");
        assert_eq!(format_volume_compact(7_890_000_000.0, 1), "7.9B");
        assert_eq!(format_volume_compact(f64::NAN, 2), NOT_AVAILABLE);
    }

    #[test]
    fn tooltip_renders_ohlcv_change_and_range() {
        let config = TooltipConfig::btcusdt_15m();
        let tooltip = build_tooltip(sample_candle(), &config);
        assert_eq!(tooltip.title, "BTCUSDT \u{b7} 15m");
        assert_eq!(tooltip.direction, CandleDirection::Up);
        assert!(tooltip.direction.is_up());
        assert_eq!(
            tooltip.value_for("Time"),
            Some("2024-01-15 09:30-09:45 UTC")
        );
        assert_eq!(tooltip.value_for("Open"), Some("67,000.00"));
        assert_eq!(tooltip.value_for("Close"), Some("67,123.45"));
        assert_eq!(tooltip.value_for("Change"), Some("+123.45 (+0.18%)"));
        assert_eq!(tooltip.value_for("Range"), Some("350.25 (+0.52%)"));
        assert_eq!(tooltip.value_for("Volume"), Some("1.23K"));
        assert_eq!(tooltip.len(), 8);
        assert!(!tooltip.is_empty());
        let text = tooltip.render();
        assert!(text.starts_with("BTCUSDT"));
        assert!(text.contains("Close: 67,123.45"));
        assert_eq!(format_tooltip_text(sample_candle(), &config), text);
    }

    #[test]
    fn tooltip_without_symbol_uses_time_title() {
        let tooltip = build_tooltip(sample_candle(), &TooltipConfig::new());
        assert_eq!(tooltip.title, "2024-01-15 09:30-09:45 UTC");
        assert_eq!(tooltip.value_for("Time"), None);
        let mut quiet = TooltipConfig::new();
        quiet.show_time = false;
        quiet.show_volume = false;
        quiet.show_change = false;
        quiet.show_range = false;
        let tooltip = build_tooltip(sample_candle(), &quiet);
        assert_eq!(tooltip.title, "Candle");
        assert_eq!(tooltip.len(), 4);
    }

    #[test]
    fn direction_and_derived_values() {
        let candle = sample_candle();
        assert!(candle.is_valid());
        let change = candle.change().unwrap_or(0.0);
        assert!((change - 123.45).abs() < 1e-9);
        let percent = candle.change_percent().unwrap_or(0.0);
        assert!((percent - 0.184_253_7).abs() < 1e-6);
        let typical = candle.typical_price().unwrap_or(0.0);
        assert!((typical - 67_091.4).abs() < 1e-9);
        assert_eq!(direction_of(10.0, 9.0), CandleDirection::Down);
        assert_eq!(direction_of(10.0, 10.0), CandleDirection::Flat);
        assert_eq!(direction_of(f64::NAN, 10.0), CandleDirection::Flat);
        assert_eq!(CandleDirection::Down.arrow(), "\u{25bc}");
        assert_eq!(CandleDirection::Flat.label(), "Flat");
    }

    #[test]
    fn malformed_candle_renders_not_available() {
        let bad = Candle::new(i64::MIN, f64::NAN, f64::INFINITY, -5.0, 0.0, -1.0);
        assert!(!bad.is_valid());
        let tooltip = build_tooltip(bad, &TooltipConfig::btcusdt_15m());
        assert_eq!(tooltip.value_for("Open"), Some(NOT_AVAILABLE));
        assert_eq!(tooltip.value_for("Change"), Some(NOT_AVAILABLE));
        assert_eq!(tooltip.value_for("Volume"), Some(NOT_AVAILABLE));
        assert_eq!(tooltip.direction, CandleDirection::Flat);
        // Extreme timestamps saturate instead of panicking.
        let _ = format_time_label(i64::MAX, 840);
        let _ = format_time_range_label(i64::MIN, u32::MAX, -720);
    }

    #[test]
    fn hover_and_nearest_handle_empty_and_out_of_range() {
        let config = TooltipConfig::btcusdt_15m();
        let candles = [
            Candle::new(0, 1.0, 2.0, 0.5, 1.5, 10.0),
            Candle::new(900_000, 1.5, 2.5, 1.0, 2.0, 20.0),
            Candle::new(1_800_000, 2.0, 3.0, 1.5, 2.5, 30.0),
        ];
        assert!(tooltip_for_hover(&candles, None, &config).is_none());
        assert!(tooltip_for_hover(&candles, Some(99), &config).is_none());
        assert!(tooltip_for_hover(&[], Some(0), &config).is_none());
        let hovered = tooltip_for_hover(&candles, Some(1), &config);
        assert_eq!(
            hovered.and_then(|tooltip| tooltip.value_for("Close").map(str::to_owned)),
            Some("2.00".to_owned())
        );
        assert_eq!(nearest_candle_index(&candles, 1_000_000), Some(1));
        assert_eq!(nearest_candle_index(&candles, 450_000), Some(0));
        assert_eq!(nearest_candle_index(&[], 0), None);
    }

    #[test]
    fn config_builders_and_clamping() {
        let config = TooltipConfig::new()
            .with_symbol("  BTCUSDT ")
            .with_timeframe_label("15m")
            .with_utc_offset_minutes(360)
            .with_price_decimals(99);
        assert_eq!(config.symbol, "BTCUSDT");
        assert_eq!(config.effective_price_decimals(), MAX_DECIMALS);
        assert_eq!(config.effective_utc_offset_minutes(), 360);
        assert_eq!(
            tooltip_title(&config).as_deref(),
            Some("BTCUSDT \u{b7} 15m")
        );
        assert_eq!(tooltip_title(&TooltipConfig::new()), None);
        assert_eq!(format_price(1.5, 99).len(), 14);
    }
}
