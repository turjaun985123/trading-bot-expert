//! Positions table view-model for the Trading Bot Expert GUI.
//!
//! This module is a self-contained, market-agnostic presentation model: it
//! holds position rows, applies text/profitability filters, sorts by column,
//! tracks a selection, computes portfolio totals, and formats cell text for
//! display. It performs no network access, holds no credentials, and makes
//! no claims about trading outcomes; unrealized profit and loss is plain
//! arithmetic on the prices supplied by the caller.

/// Epsilon used when deciding whether a value counts as zero.
pub const EPSILON: f64 = 1e-9;

/// Returns `value` unchanged when finite, otherwise `0.0`.
///
/// GUI models must never render `NaN` or infinity, so every numeric input is
/// funnelled through this helper before it is stored or displayed.
pub fn sanitize(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Direction of a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PositionSide {
    /// Long position: profits when the mark price rises above entry.
    #[default]
    Long,
    /// Short position: profits when the mark price falls below entry.
    Short,
}

impl PositionSide {
    /// Short human-readable label, e.g. `"Long"`.
    pub fn label(self) -> &'static str {
        match self {
            PositionSide::Long => "Long",
            PositionSide::Short => "Short",
        }
    }

    /// Sign multiplier applied to price movement: `+1.0` long, `-1.0` short.
    pub fn sign(self) -> f64 {
        match self {
            PositionSide::Long => 1.0,
            PositionSide::Short => -1.0,
        }
    }

    /// Whether this is a long position.
    pub fn is_long(self) -> bool {
        matches!(self, PositionSide::Long)
    }

    /// Whether this is a short position.
    pub fn is_short(self) -> bool {
        matches!(self, PositionSide::Short)
    }

    /// The opposite side.
    pub fn opposite(self) -> PositionSide {
        match self {
            PositionSide::Long => PositionSide::Short,
            PositionSide::Short => PositionSide::Long,
        }
    }
}

/// Horizontal alignment hint for a table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnAlignment {
    /// Left-aligned text.
    Left,
    /// Centered text.
    Center,
    /// Right-aligned text, typical for numbers.
    Right,
}

/// A column of the positions table; also usable as a sort key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionColumn {
    /// Trading symbol, e.g. `BTCUSDT`.
    Symbol,
    /// Long or short.
    Side,
    /// Position quantity in base units.
    Quantity,
    /// Average entry price.
    EntryPrice,
    /// Current mark price.
    MarkPrice,
    /// Mark-price notional value.
    Notional,
    /// Unrealized profit or loss in quote currency.
    UnrealizedPnl,
    /// Unrealized profit or loss as a percentage of cost basis.
    PnlPercent,
}

impl PositionColumn {
    /// All columns in display order.
    pub fn all() -> [PositionColumn; 8] {
        [
            PositionColumn::Symbol,
            PositionColumn::Side,
            PositionColumn::Quantity,
            PositionColumn::EntryPrice,
            PositionColumn::MarkPrice,
            PositionColumn::Notional,
            PositionColumn::UnrealizedPnl,
            PositionColumn::PnlPercent,
        ]
    }

    /// Column header text.
    pub fn header(self) -> &'static str {
        match self {
            PositionColumn::Symbol => "Symbol",
            PositionColumn::Side => "Side",
            PositionColumn::Quantity => "Quantity",
            PositionColumn::EntryPrice => "Entry",
            PositionColumn::MarkPrice => "Mark",
            PositionColumn::Notional => "Notional",
            PositionColumn::UnrealizedPnl => "Unrealized P&L",
            PositionColumn::PnlPercent => "P&L %",
        }
    }

    /// Preferred alignment for cells in this column.
    pub fn alignment(self) -> ColumnAlignment {
        match self {
            PositionColumn::Symbol => ColumnAlignment::Left,
            PositionColumn::Side => ColumnAlignment::Center,
            _ => ColumnAlignment::Right,
        }
    }

    /// Suggested column width in character units for layout code.
    pub fn width_hint(self) -> u16 {
        match self {
            PositionColumn::Symbol => 14,
            PositionColumn::Side => 8,
            PositionColumn::Quantity => 16,
            PositionColumn::EntryPrice => 14,
            PositionColumn::MarkPrice => 14,
            PositionColumn::Notional => 16,
            PositionColumn::UnrealizedPnl => 16,
            PositionColumn::PnlPercent => 10,
        }
    }

    /// Whether the column holds a numeric value (and sorts numerically).
    pub fn is_numeric(self) -> bool {
        !matches!(self, PositionColumn::Symbol | PositionColumn::Side)
    }
}

/// Sort direction for the positions table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortDirection {
    /// Smallest / A-first ordering.
    #[default]
    Ascending,
    /// Largest / Z-first ordering.
    Descending,
}

impl SortDirection {
    /// The opposite direction, for header-click toggling.
    pub fn toggled(self) -> SortDirection {
        match self {
            SortDirection::Ascending => SortDirection::Descending,
            SortDirection::Descending => SortDirection::Ascending,
        }
    }

    /// Arrow glyph a header can show for this direction.
    pub fn indicator(self) -> &'static str {
        match self {
            SortDirection::Ascending => "\u{25b2}",
            SortDirection::Descending => "\u{25bc}",
        }
    }
}

/// One row of the positions table.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionRow {
    /// Trading symbol, normalized to trimmed upper-case.
    pub symbol: String,
    /// Long or short.
    pub side: PositionSide,
    /// Position quantity in base units; always non-negative.
    pub quantity: f64,
    /// Average entry price in quote currency; always non-negative.
    pub entry_price: f64,
    /// Current mark price in quote currency; always non-negative.
    pub mark_price: f64,
}

impl PositionRow {
    /// Creates a row, normalizing the symbol and clamping numeric inputs to
    /// finite, non-negative values so the table can never render nonsense.
    pub fn new(
        symbol: &str,
        side: PositionSide,
        quantity: f64,
        entry_price: f64,
        mark_price: f64,
    ) -> PositionRow {
        PositionRow {
            symbol: symbol.trim().to_uppercase(),
            side,
            quantity: sanitize(quantity).max(0.0),
            entry_price: sanitize(entry_price).max(0.0),
            mark_price: sanitize(mark_price).max(0.0),
        }
    }

    /// Updates the mark price, ignoring non-finite or negative input.
    pub fn set_mark_price(&mut self, mark_price: f64) {
        self.mark_price = sanitize(mark_price).max(0.0);
    }

    /// Whether the position has effectively zero quantity.
    pub fn is_empty(&self) -> bool {
        self.quantity <= EPSILON
    }

    /// Cost basis: quantity times entry price.
    pub fn cost_basis(&self) -> f64 {
        sanitize(self.quantity * self.entry_price)
    }

    /// Current notional value: quantity times mark price.
    pub fn notional(&self) -> f64 {
        sanitize(self.quantity * self.mark_price)
    }

    /// Signed price movement in the position's favour, per unit.
    pub fn price_change(&self) -> f64 {
        sanitize((self.mark_price - self.entry_price) * self.side.sign())
    }

    /// Unrealized profit or loss in quote currency.
    pub fn unrealized_pnl(&self) -> f64 {
        sanitize(self.price_change() * self.quantity)
    }

    /// Unrealized profit or loss as a percentage of the cost basis.
    ///
    /// Returns `0.0` when the cost basis is effectively zero, rather than
    /// dividing by zero.
    pub fn pnl_percent(&self) -> f64 {
        let cost = self.cost_basis();
        if cost <= EPSILON {
            0.0
        } else {
            sanitize(self.unrealized_pnl() / cost * 100.0)
        }
    }

    /// Whether the position is currently in profit beyond [`EPSILON`].
    pub fn is_profitable(&self) -> bool {
        self.unrealized_pnl() > EPSILON
    }

    /// Whether the position is currently at a loss beyond [`EPSILON`].
    pub fn is_losing(&self) -> bool {
        self.unrealized_pnl() < -EPSILON
    }

    /// Whether the position is effectively flat on profit and loss.
    pub fn is_flat(&self) -> bool {
        !self.is_profitable() && !self.is_losing()
    }

    /// Numeric value of a column, for sorting and aggregation.
    ///
    /// Text columns return `0.0`; callers sort those by their text instead.
    pub fn numeric_value(&self, column: PositionColumn) -> f64 {
        match column {
            PositionColumn::Symbol | PositionColumn::Side => 0.0,
            PositionColumn::Quantity => self.quantity,
            PositionColumn::EntryPrice => self.entry_price,
            PositionColumn::MarkPrice => self.mark_price,
            PositionColumn::Notional => self.notional(),
            PositionColumn::UnrealizedPnl => self.unrealized_pnl(),
            PositionColumn::PnlPercent => self.pnl_percent(),
        }
    }

    /// Formatted display text for one column of this row.
    pub fn cell_text(&self, column: PositionColumn) -> String {
        match column {
            PositionColumn::Symbol => self.symbol.clone(),
            PositionColumn::Side => self.side.label().to_string(),
            PositionColumn::Quantity => format_quantity(self.quantity),
            PositionColumn::EntryPrice => format_price(self.entry_price),
            PositionColumn::MarkPrice => format_price(self.mark_price),
            PositionColumn::Notional => format_money(self.notional()),
            PositionColumn::UnrealizedPnl => format_signed_money(self.unrealized_pnl()),
            PositionColumn::PnlPercent => format_percent(self.pnl_percent()),
        }
    }

    /// Formatted display text for every column, in display order.
    pub fn cells(&self) -> Vec<String> {
        PositionColumn::all()
            .iter()
            .map(|column| self.cell_text(*column))
            .collect()
    }

    /// Whether the row matches a case-insensitive symbol/side text filter.
    ///
    /// An empty or whitespace-only filter matches every row.
    pub fn matches_filter(&self, filter: &str) -> bool {
        let needle = filter.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        self.symbol.to_lowercase().contains(&needle)
            || self.side.label().to_lowercase().contains(&needle)
    }
}

/// Aggregate figures over a set of position rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PositionsTotals {
    /// Number of rows included.
    pub count: usize,
    /// Sum of mark-price notionals.
    pub total_notional: f64,
    /// Sum of cost bases.
    pub total_cost_basis: f64,
    /// Sum of unrealized profit and loss.
    pub total_unrealized_pnl: f64,
    /// Total profit or loss as a percentage of total cost basis.
    pub pnl_percent: f64,
    /// Rows currently in profit.
    pub winners: usize,
    /// Rows currently at a loss.
    pub losers: usize,
    /// Rows effectively flat.
    pub flat: usize,
    /// Symbol of the row with the largest notional, if any row exists.
    pub largest_symbol: Option<String>,
}

impl PositionsTotals {
    /// Totals for an empty table.
    pub fn empty() -> PositionsTotals {
        PositionsTotals {
            count: 0,
            total_notional: 0.0,
            total_cost_basis: 0.0,
            total_unrealized_pnl: 0.0,
            pnl_percent: 0.0,
            winners: 0,
            losers: 0,
            flat: 0,
            largest_symbol: None,
        }
    }

    /// Computes totals over the given rows; an empty slice yields
    /// [`PositionsTotals::empty`].
    pub fn from_rows(rows: &[&PositionRow]) -> PositionsTotals {
        let mut totals = PositionsTotals::empty();
        let mut largest_notional = f64::NEG_INFINITY;
        for row in rows {
            totals.count = totals.count.saturating_add(1);
            totals.total_notional = sanitize(totals.total_notional + row.notional());
            totals.total_cost_basis = sanitize(totals.total_cost_basis + row.cost_basis());
            totals.total_unrealized_pnl =
                sanitize(totals.total_unrealized_pnl + row.unrealized_pnl());
            if row.is_profitable() {
                totals.winners = totals.winners.saturating_add(1);
            } else if row.is_losing() {
                totals.losers = totals.losers.saturating_add(1);
            } else {
                totals.flat = totals.flat.saturating_add(1);
            }
            if row.notional() > largest_notional {
                largest_notional = row.notional();
                totals.largest_symbol = Some(row.symbol.clone());
            }
        }
        if totals.total_cost_basis > EPSILON {
            totals.pnl_percent =
                sanitize(totals.total_unrealized_pnl / totals.total_cost_basis * 100.0);
        }
        totals
    }

    /// One-line summary suitable for a status bar.
    pub fn summary_line(&self) -> String {
        format!(
            "{} position(s) | notional {} | unrealized {} ({})",
            self.count,
            format_money(self.total_notional),
            format_signed_money(self.total_unrealized_pnl),
            format_percent(self.pnl_percent),
        )
    }
}

/// View-model backing the positions table widget.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionsTableModel {
    /// All rows, in insertion order; filtering and sorting are view-only.
    pub rows: Vec<PositionRow>,
    /// Case-insensitive text filter applied to symbol and side.
    pub filter_text: String,
    /// Column the visible rows are sorted by.
    pub sort_column: PositionColumn,
    /// Direction of the current sort.
    pub sort_direction: SortDirection,
    /// When true, only profitable rows are visible.
    pub show_only_profitable: bool,
    /// When true, only losing rows are visible.
    pub show_only_losing: bool,
    /// Rows with notional below this value are hidden; `0.0` shows all.
    pub min_notional: f64,
    /// Symbol of the selected row, if any.
    pub selected_symbol: Option<String>,
}

impl PositionsTableModel {
    /// Creates an empty model sorted by symbol ascending.
    pub fn new() -> PositionsTableModel {
        PositionsTableModel {
            rows: Vec::new(),
            filter_text: String::new(),
            sort_column: PositionColumn::Symbol,
            sort_direction: SortDirection::Ascending,
            show_only_profitable: false,
            show_only_losing: false,
            min_notional: 0.0,
            selected_symbol: None,
        }
    }

    /// Creates a model pre-populated with rows.
    pub fn with_rows(rows: Vec<PositionRow>) -> PositionsTableModel {
        let mut model = PositionsTableModel::new();
        for row in rows {
            model.add_row(row);
        }
        model
    }

    /// Replaces all rows, dropping a selection that no longer exists.
    pub fn set_rows(&mut self, rows: Vec<PositionRow>) {
        self.rows.clear();
        for row in rows {
            self.add_row(row);
        }
        self.prune_selection();
    }

    /// Adds a row, merging into an existing row with the same symbol and
    /// side using a quantity-weighted average entry price.
    ///
    /// Rows with an empty symbol are ignored.
    pub fn add_row(&mut self, row: PositionRow) {
        if row.symbol.is_empty() {
            return;
        }
        if let Some(existing) = self
            .rows
            .iter_mut()
            .find(|held| held.symbol == row.symbol && held.side == row.side)
        {
            let combined_quantity = existing.quantity + row.quantity;
            if combined_quantity > EPSILON {
                let weighted = existing.cost_basis() + row.cost_basis();
                existing.entry_price = sanitize(weighted / combined_quantity).max(0.0);
            }
            existing.quantity = sanitize(combined_quantity).max(0.0);
            existing.mark_price = row.mark_price;
        } else {
            self.rows.push(row);
        }
    }

    /// Removes every row for `symbol` (case-insensitive); returns how many
    /// rows were removed.
    pub fn remove_symbol(&mut self, symbol: &str) -> usize {
        let target = symbol.trim().to_uppercase();
        let before = self.rows.len();
        self.rows.retain(|row| row.symbol != target);
        self.prune_selection();
        before.saturating_sub(self.rows.len())
    }

    /// Removes all rows and clears the selection.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.selected_symbol = None;
    }

    /// Total number of rows before filtering.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Whether the model holds no rows at all.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Sets the text filter; whitespace is trimmed.
    pub fn set_filter(&mut self, filter: &str) {
        self.filter_text = filter.trim().to_string();
    }

    /// Sets the minimum visible notional; non-finite or negative input
    /// becomes `0.0` (show everything).
    pub fn set_min_notional(&mut self, min_notional: f64) {
        self.min_notional = sanitize(min_notional).max(0.0);
    }

    /// Handles a column-header click: clicking the active column toggles the
    /// direction, clicking a new column sorts ascending by it.
    pub fn click_column(&mut self, column: PositionColumn) {
        if self.sort_column == column {
            self.sort_direction = self.sort_direction.toggled();
        } else {
            self.sort_column = column;
            self.sort_direction = SortDirection::Ascending;
        }
    }

    /// Header labels in display order, with a sort arrow on the active
    /// column.
    pub fn headers(&self) -> Vec<String> {
        PositionColumn::all()
            .iter()
            .map(|column| {
                if *column == self.sort_column {
                    format!("{} {}", column.header(), self.sort_direction.indicator())
                } else {
                    column.header().to_string()
                }
            })
            .collect()
    }

    /// Whether a row passes the current filters.
    pub fn is_visible(&self, row: &PositionRow) -> bool {
        if !row.matches_filter(&self.filter_text) {
            return false;
        }
        if self.show_only_profitable && !row.is_profitable() {
            return false;
        }
        if self.show_only_losing && !row.is_losing() {
            return false;
        }
        row.notional() >= self.min_notional
    }

    /// Rows passing the filters, ordered by the current sort.
    ///
    /// Ties break by symbol then side so ordering is deterministic.
    pub fn visible_rows(&self) -> Vec<&PositionRow> {
        let mut visible: Vec<&PositionRow> = self
            .rows
            .iter()
            .filter(|row| self.is_visible(row))
            .collect();
        let column = self.sort_column;
        let direction = self.sort_direction;
        visible.sort_by(|a, b| {
            let primary = match column {
                PositionColumn::Symbol => a.symbol.cmp(&b.symbol),
                PositionColumn::Side => a.side.label().cmp(b.side.label()),
                _ => a.numeric_value(column).total_cmp(&b.numeric_value(column)),
            };
            let ordered = match direction {
                SortDirection::Ascending => primary,
                SortDirection::Descending => primary.reverse(),
            };
            ordered
                .then_with(|| a.symbol.cmp(&b.symbol))
                .then_with(|| a.side.label().cmp(b.side.label()))
        });
        visible
    }

    /// Number of rows passing the filters.
    pub fn visible_count(&self) -> usize {
        self.rows.iter().filter(|row| self.is_visible(row)).count()
    }

    /// Totals over the visible (filtered) rows.
    pub fn visible_totals(&self) -> PositionsTotals {
        let visible = self.visible_rows();
        PositionsTotals::from_rows(&visible)
    }

    /// Totals over every row, ignoring filters.
    pub fn totals(&self) -> PositionsTotals {
        let all: Vec<&PositionRow> = self.rows.iter().collect();
        PositionsTotals::from_rows(&all)
    }

    /// Selects the row for `symbol` if it exists; returns whether the
    /// selection was applied.
    pub fn select(&mut self, symbol: &str) -> bool {
        let target = symbol.trim().to_uppercase();
        if self.rows.iter().any(|row| row.symbol == target) {
            self.selected_symbol = Some(target);
            true
        } else {
            false
        }
    }

    /// Clears any selection.
    pub fn clear_selection(&mut self) {
        self.selected_symbol = None;
    }

    /// The selected row, if the selection still refers to a held row.
    pub fn selected_row(&self) -> Option<&PositionRow> {
        let symbol = self.selected_symbol.as_ref()?;
        self.rows.iter().find(|row| &row.symbol == symbol)
    }

    /// Index of the selection within the visible rows, if visible.
    pub fn selected_visible_index(&self) -> Option<usize> {
        let symbol = self.selected_symbol.as_ref()?;
        self.visible_rows()
            .iter()
            .position(|row| &row.symbol == symbol)
    }

    /// Moves the selection by `delta` visible rows, clamping at both ends.
    ///
    /// With no selection, a positive delta selects the first visible row and
    /// a negative delta the last. Returns whether a row is selected after
    /// the move; on an empty view nothing is selected.
    pub fn move_selection(&mut self, delta: i64) -> bool {
        let symbols: Vec<String> = self
            .visible_rows()
            .iter()
            .map(|row| row.symbol.clone())
            .collect();
        if symbols.is_empty() {
            self.selected_symbol = None;
            return false;
        }
        let last = i64::try_from(symbols.len().saturating_sub(1)).unwrap_or(i64::MAX);
        let current = self
            .selected_visible_index()
            .and_then(|index| i64::try_from(index).ok());
        let target = match current {
            Some(index) => index.saturating_add(delta).clamp(0, last),
            None => {
                if delta < 0 {
                    last
                } else {
                    0
                }
            }
        };
        let index = usize::try_from(target).unwrap_or(0);
        self.selected_symbol = symbols.get(index).cloned();
        self.selected_symbol.is_some()
    }

    /// Drops the selection when its row no longer exists.
    pub fn prune_selection(&mut self) {
        if self.selected_row().is_none() {
            self.selected_symbol = None;
        }
    }

    /// Status-bar summary over the visible rows.
    pub fn summary_line(&self) -> String {
        self.visible_totals().summary_line()
    }
}

impl Default for PositionsTableModel {
    fn default() -> Self {
        PositionsTableModel::new()
    }
}

/// Inserts thousands separators into the integer part of a decimal string.
pub fn group_thousands(decimal: &str) -> String {
    let (sign, unsigned) = match decimal.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", decimal),
    };
    let (integer, fraction) = match unsigned.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (unsigned, None),
    };
    let digits: Vec<char> = integer.chars().collect();
    let mut grouped = String::new();
    for (index, digit) in digits.iter().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(*digit);
    }
    if grouped.is_empty() {
        grouped.push('0');
    }
    match fraction {
        Some(fraction) => format!("{sign}{grouped}.{fraction}"),
        None => format!("{sign}{grouped}"),
    }
}

/// Formats a quote-currency amount as e.g. `$1,234.56` or `-$42.00`.
pub fn format_money(value: f64) -> String {
    let value = sanitize(value);
    if value < 0.0 {
        format!("-${}", group_thousands(&format!("{:.2}", -value)))
    } else {
        format!("${}", group_thousands(&format!("{value:.2}")))
    }
}

/// Formats a quote-currency amount with an explicit sign, e.g. `+$12.30`,
/// `-$4.00`, or `$0.00` for an effectively zero value.
pub fn format_signed_money(value: f64) -> String {
    let value = sanitize(value);
    if value > EPSILON {
        format!("+{}", format_money(value))
    } else if value < -EPSILON {
        format_money(value)
    } else {
        format_money(0.0)
    }
}

/// Formats a percentage with sign and two decimals, e.g. `+2.50%`.
pub fn format_percent(value: f64) -> String {
    let value = sanitize(value);
    if value > EPSILON {
        format!("+{value:.2}%")
    } else if value < -EPSILON {
        format!("{value:.2}%")
    } else {
        "0.00%".to_string()
    }
}

/// Formats a price with magnitude-appropriate precision: two decimals at or
/// above 100, four at or above 1, otherwise up to eight with trailing zeros
/// trimmed. Thousands are grouped.
pub fn format_price(value: f64) -> String {
    let value = sanitize(value);
    let magnitude = value.abs();
    if magnitude >= 100.0 {
        group_thousands(&format!("{value:.2}"))
    } else if magnitude >= 1.0 {
        group_thousands(&format!("{value:.4}"))
    } else {
        trim_decimal(&format!("{value:.8}"))
    }
}

/// Formats a quantity with up to eight decimals, trailing zeros trimmed and
/// thousands grouped, e.g. `1,234.5`.
pub fn format_quantity(value: f64) -> String {
    let value = sanitize(value);
    group_thousands(&trim_decimal(&format!("{value:.8}")))
}

/// Trims trailing zeros and a dangling decimal point from a decimal string,
/// normalizing negative zero to `0`.
pub fn trim_decimal(decimal: &str) -> String {
    let trimmed = if decimal.contains('.') {
        decimal.trim_end_matches('0').trim_end_matches('.')
    } else {
        decimal
    };
    if trimmed.is_empty() || trimmed == "-0" || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    fn sample_model() -> PositionsTableModel {
        PositionsTableModel::with_rows(vec![
            PositionRow::new("btcusdt", PositionSide::Long, 0.5, 40_000.0, 44_000.0),
            PositionRow::new("ETHUSDT", PositionSide::Long, 10.0, 2_000.0, 1_800.0),
            PositionRow::new("SOLUSDT", PositionSide::Short, 100.0, 100.0, 90.0),
        ])
    }

    #[test]
    fn row_arithmetic_for_long_and_short() {
        let long = PositionRow::new("BTCUSDT", PositionSide::Long, 0.5, 40_000.0, 44_000.0);
        assert_close(long.cost_basis(), 20_000.0);
        assert_close(long.notional(), 22_000.0);
        assert_close(long.unrealized_pnl(), 2_000.0);
        assert_close(long.pnl_percent(), 10.0);
        assert!(long.is_profitable());

        let short = PositionRow::new("SOLUSDT", PositionSide::Short, 100.0, 100.0, 90.0);
        assert_close(short.unrealized_pnl(), 1_000.0);
        assert_close(short.pnl_percent(), 10.0);

        let losing_short = PositionRow::new("SOLUSDT", PositionSide::Short, 100.0, 100.0, 110.0);
        assert_close(losing_short.unrealized_pnl(), -1_000.0);
        assert!(losing_short.is_losing());
    }

    #[test]
    fn invalid_inputs_are_sanitized() {
        let row = PositionRow::new(
            "  ethusdt ",
            PositionSide::Long,
            f64::NAN,
            -5.0,
            f64::INFINITY,
        );
        assert_eq!(row.symbol, "ETHUSDT");
        assert_close(row.quantity, 0.0);
        assert_close(row.entry_price, 0.0);
        assert_close(row.mark_price, 0.0);
        assert_close(row.pnl_percent(), 0.0);
        assert!(row.is_flat());
        assert!(row.is_empty());
    }

    #[test]
    fn add_row_merges_with_weighted_entry() {
        let mut model = PositionsTableModel::new();
        model.add_row(PositionRow::new(
            "BTCUSDT",
            PositionSide::Long,
            1.0,
            100.0,
            110.0,
        ));
        model.add_row(PositionRow::new(
            "BTCUSDT",
            PositionSide::Long,
            3.0,
            200.0,
            210.0,
        ));
        model.add_row(PositionRow::new("  ", PositionSide::Long, 1.0, 1.0, 1.0));
        assert_eq!(model.row_count(), 1);
        let row = &model.rows[0];
        assert_close(row.quantity, 4.0);
        assert_close(row.entry_price, 175.0);
        assert_close(row.mark_price, 210.0);
    }

    #[test]
    fn filtering_sorting_and_totals() {
        let mut model = sample_model();
        assert_eq!(model.visible_count(), 3);
        let totals = model.totals();
        assert_eq!(totals.count, 3);
        assert_eq!(totals.winners, 2);
        assert_eq!(totals.losers, 1);
        assert_close(totals.total_unrealized_pnl, 1_000.0);
        assert_eq!(totals.largest_symbol.as_deref(), Some("BTCUSDT"));

        model.set_filter("eth");
        assert_eq!(model.visible_count(), 1);
        assert_eq!(model.visible_rows()[0].symbol, "ETHUSDT");

        model.set_filter("");
        model.show_only_profitable = true;
        assert_eq!(model.visible_count(), 2);

        model.show_only_profitable = false;
        model.click_column(PositionColumn::UnrealizedPnl);
        model.click_column(PositionColumn::UnrealizedPnl);
        assert_eq!(model.sort_direction, SortDirection::Descending);
        let symbols: Vec<&str> = model
            .visible_rows()
            .iter()
            .map(|row| row.symbol.as_str())
            .collect();
        assert_eq!(symbols, vec!["BTCUSDT", "SOLUSDT", "ETHUSDT"]);
        assert!(model.headers()[6].contains("Unrealized P&L"));
    }

    #[test]
    fn selection_moves_and_clamps() {
        let mut model = sample_model();
        assert!(model.selected_row().is_none());
        assert!(model.move_selection(1));
        assert_eq!(model.selected_symbol.as_deref(), Some("BTCUSDT"));
        assert!(model.move_selection(1));
        assert_eq!(model.selected_symbol.as_deref(), Some("ETHUSDT"));
        assert!(model.move_selection(99));
        assert_eq!(model.selected_symbol.as_deref(), Some("SOLUSDT"));
        assert!(model.move_selection(-99));
        assert_eq!(model.selected_symbol.as_deref(), Some("BTCUSDT"));
        assert_eq!(model.remove_symbol("btcusdt"), 1);
        assert!(model.selected_symbol.is_none());

        let mut empty = PositionsTableModel::new();
        assert!(empty.is_empty());
        assert!(!empty.move_selection(1));
        assert_eq!(empty.visible_totals().count, 0);
        assert!(empty.summary_line().contains("0 position(s)"));
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(format_money(1_234.5), "$1,234.50");
        assert_eq!(format_money(-42.0), "-$42.00");
        assert_eq!(format_signed_money(12.3), "+$12.30");
        assert_eq!(format_signed_money(0.0), "$0.00");
        assert_eq!(format_percent(2.5), "+2.50%");
        assert_eq!(format_percent(-1.25), "-1.25%");
        assert_eq!(format_percent(f64::NAN), "0.00%");
        assert_eq!(format_price(44_000.0), "44,000.00");
        assert_eq!(format_price(1.5), "1.5000");
        assert_eq!(format_price(0.123_456_789), "0.12345679");
        assert_eq!(format_quantity(1_234.5), "1,234.5");
        assert_eq!(format_quantity(0.0), "0");
        assert_eq!(group_thousands("-1234567.89"), "-1,234,567.89");
    }

    #[test]
    fn cells_follow_column_order() {
        let row = PositionRow::new("BTCUSDT", PositionSide::Long, 0.5, 40_000.0, 44_000.0);
        let cells = row.cells();
        assert_eq!(cells.len(), PositionColumn::all().len());
        assert_eq!(cells[0], "BTCUSDT");
        assert_eq!(cells[1], "Long");
        assert_eq!(cells[6], "+$2,000.00");
        assert_eq!(cells[7], "+10.00%");
        assert!(row.matches_filter("btc"));
        assert!(row.matches_filter("long"));
        assert!(!row.matches_filter("eth"));
    }
}
