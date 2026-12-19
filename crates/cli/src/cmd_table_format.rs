//! Plain-text table formatter for CLI output.
//!
//! Renders headers and rows as aligned monospace text in one of three
//! styles: [`TableStyle::AsciiBox`] (boxed with `+---+` borders),
//! [`TableStyle::Plain`] (space-separated with a dashed header rule),
//! and [`TableStyle::Markdown`] (GitHub-flavoured pipe table).
//!
//! Features:
//! - Per-column left / centre / right alignment.
//! - Optional per-column minimum and maximum widths; over-long cell
//!   text is word-wrapped (or hard-truncated when wrapping is off).
//! - Multi-line cells (`'\n'` inside a cell) expand the row height.
//! - Ragged rows are normalised: missing cells become empty and
//!   surplus cells are dropped, so rendering never panics.
//! - Widths are measured in terminal columns with a small built-in
//!   wide-character table (CJK, fullwidth forms, common emoji ranges),
//!   so aligned output stays aligned for non-ASCII text.
//!
//! The module is std-only and fully standalone: no network, no I/O,
//! no external crates. It only formats strings it is given.

/// Horizontal alignment of a column's contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Alignment {
    /// Pad on the right; text hugs the left edge.
    #[default]
    Left,
    /// Pad on both sides as evenly as possible.
    Center,
    /// Pad on the left; text hugs the right edge.
    Right,
}

/// Visual style used when rendering a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TableStyle {
    /// Boxed table: `+---+` borders and `|` column separators.
    #[default]
    AsciiBox,
    /// Space-separated columns with a `---` rule under the header.
    Plain,
    /// Markdown pipe table with a `| --- |` separator row.
    Markdown,
}

/// Specification for a single column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Header text shown in the first row (may be empty).
    pub header: String,
    /// Alignment applied to header and body cells.
    pub alignment: Alignment,
    /// Minimum content width in terminal columns (0 = no minimum).
    pub min_width: usize,
    /// Maximum content width in terminal columns (`None` = unbounded).
    /// Text longer than this is wrapped or truncated; see
    /// [`Table::wrap_cells`].
    pub max_width: Option<usize>,
}

impl Column {
    /// Creates a left-aligned column with no width limits.
    pub fn new(header: impl Into<String>) -> Self {
        Self {
            header: header.into(),
            alignment: Alignment::Left,
            min_width: 0,
            max_width: None,
        }
    }

    /// Sets the column alignment (builder style).
    pub fn with_alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets the minimum content width (builder style).
    pub fn with_min_width(mut self, min_width: usize) -> Self {
        self.min_width = min_width;
        self
    }

    /// Sets the maximum content width (builder style).
    ///
    /// A `max_width` of 0 is treated as 1 so a column never vanishes.
    pub fn with_max_width(mut self, max_width: usize) -> Self {
        self.max_width = Some(max_width.max(1));
        self
    }
}

/// A plain-text table: column specs plus string rows.
///
/// Build with [`Table::new`], push rows with [`Table::add_row`], then
/// call [`Table::render`]. All lengths are terminal columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Column specifications, left to right.
    pub columns: Vec<Column>,
    /// Body rows; each row is normalised to `columns.len()` cells
    /// at render time.
    pub rows: Vec<Vec<String>>,
    /// Rendering style.
    pub style: TableStyle,
    /// Spaces of padding on each side of every cell (boxed/markdown).
    pub padding: usize,
    /// Whether to print the header row (and its separator).
    pub show_header: bool,
    /// When `true`, over-long text wraps onto extra lines; when
    /// `false`, it is truncated with a trailing `...`.
    pub wrap_cells: bool,
    /// Text rendered for a table with no columns at all.
    pub empty_message: String,
}

impl Default for Table {
    fn default() -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            style: TableStyle::default(),
            padding: 1,
            show_header: true,
            wrap_cells: true,
            empty_message: String::new(),
        }
    }
}

impl Table {
    /// Creates an empty table with the given column headers.
    pub fn new<I, S>(headers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            columns: headers.into_iter().map(Column::new).collect(),
            ..Self::default()
        }
    }

    /// Creates a table from full column specifications.
    pub fn with_columns(columns: Vec<Column>) -> Self {
        Self {
            columns,
            ..Self::default()
        }
    }

    /// Sets the rendering style (builder style).
    pub fn with_style(mut self, style: TableStyle) -> Self {
        self.style = style;
        self
    }

    /// Sets cell padding in spaces per side (builder style).
    pub fn with_padding(mut self, padding: usize) -> Self {
        self.padding = padding;
        self
    }

    /// Sets whether the header row is printed (builder style).
    pub fn with_header(mut self, show_header: bool) -> Self {
        self.show_header = show_header;
        self
    }

    /// Sets wrapping vs. truncation for over-long cells.
    pub fn with_wrap(mut self, wrap_cells: bool) -> Self {
        self.wrap_cells = wrap_cells;
        self
    }

    /// Sets the alignment of column `index`, if it exists.
    pub fn set_alignment(&mut self, index: usize, alignment: Alignment) {
        if let Some(column) = self.columns.get_mut(index) {
            column.alignment = alignment;
        }
    }

    /// Appends one row. Short rows are padded with empty cells and
    /// long rows are truncated at render time.
    pub fn add_row<I, S>(&mut self, row: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.rows.push(row.into_iter().map(Into::into).collect());
    }

    /// Number of columns.
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Number of body rows.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// True when the table has no columns and no rows.
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.rows.is_empty()
    }

    /// Content width of each column after applying min/max limits
    /// and measuring header plus every (possibly wrapped) cell line.
    pub fn column_widths(&self) -> Vec<usize> {
        let mut widths: Vec<usize> = self
            .columns
            .iter()
            .map(|c| {
                let header_w = if self.show_header {
                    c.header
                        .split('\n')
                        .map(display_width)
                        .max()
                        .unwrap_or(0)
                } else {
                    0
                };
                header_w.max(c.min_width)
            })
            .collect();
        for row in &self.rows {
            for (index, width) in widths.iter_mut().enumerate() {
                if let Some(cell) = row.get(index) {
                    for line in cell.split('\n') {
                        *width = (*width).max(display_width(line));
                    }
                }
            }
        }
        for (width, column) in widths.iter_mut().zip(self.columns.iter()) {
            if let Some(max) = column.max_width {
                *width = (*width).min(max.max(1));
            }
            // A zero-width column still needs one column of room so
            // separators and padding stay well formed.
            *width = (*width).max(1);
        }
        widths
    }

    /// Renders the table as a single string with `'\n'` line endings
    /// and no trailing newline. A table with no columns renders as
    /// [`Table::empty_message`] (empty by default).
    pub fn render(&self) -> String {
        self.render_lines().join("\n")
    }

    /// Renders the table as a vector of lines (no line endings).
    pub fn render_lines(&self) -> Vec<String> {
        if self.columns.is_empty() {
            if self.empty_message.is_empty() {
                return Vec::new();
            }
            return vec![self.empty_message.clone()];
        }
        let widths = self.column_widths();
        let mut lines: Vec<String> = Vec::new();
        match self.style {
            TableStyle::AsciiBox => self.render_boxed(&widths, &mut lines),
            TableStyle::Plain => self.render_plain(&widths, &mut lines),
            TableStyle::Markdown => self.render_markdown(&widths, &mut lines),
        }
        lines
    }

    /// Expands one logical row into physical lines of padded cells.
    ///
    /// Each cell is split on `'\n'`, then each piece is wrapped or
    /// truncated to its column width. The result has one entry per
    /// physical line, each holding one padded string per column.
    fn expand_row(&self, cells: &[String], widths: &[usize]) -> Vec<Vec<String>> {
        let mut per_column: Vec<Vec<String>> = Vec::with_capacity(widths.len());
        for (index, width) in widths.iter().enumerate() {
            let raw = cells.get(index).map_or("", String::as_str);
            let mut pieces: Vec<String> = Vec::new();
            for part in raw.split('\n') {
                if self.wrap_cells {
                    pieces.extend(wrap_text(part, *width));
                } else {
                    pieces.push(truncate_text(part, *width));
                }
            }
            if pieces.is_empty() {
                pieces.push(String::new());
            }
            per_column.push(pieces);
        }
        let height = per_column.iter().map(Vec::len).max().unwrap_or(1);
        let mut physical: Vec<Vec<String>> = Vec::with_capacity(height);
        for line_index in 0..height {
            let mut line: Vec<String> = Vec::with_capacity(widths.len());
            for (index, width) in widths.iter().enumerate() {
                let text = per_column
                    .get(index)
                    .and_then(|pieces| pieces.get(line_index))
                    .map_or("", String::as_str);
                let alignment = self
                    .columns
                    .get(index)
                    .map_or(Alignment::Left, |c| c.alignment);
                line.push(pad_text(text, *width, alignment));
            }
            physical.push(line);
        }
        physical
    }

    /// Header cells as a row, honouring `show_header`.
    fn header_cells(&self) -> Vec<String> {
        self.columns.iter().map(|c| c.header.clone()).collect()
    }

    /// Renders the boxed style into `lines`.
    fn render_boxed(&self, widths: &[usize], lines: &mut Vec<String>) {
        let border = self.border_line(widths, '+', '-');
        lines.push(border.clone());
        if self.show_header {
            for line in self.expand_row(&self.header_cells(), widths) {
                lines.push(self.boxed_line(&line));
            }
            lines.push(border.clone());
        }
        for row in &self.rows {
            for line in self.expand_row(row, widths) {
                lines.push(self.boxed_line(&line));
            }
        }
        lines.push(border);
    }

    /// One boxed content line: `| cell | cell |`.
    fn boxed_line(&self, cells: &[String]) -> String {
        let pad = " ".repeat(self.padding);
        let mut out = String::from("|");
        for cell in cells {
            out.push_str(&pad);
            out.push_str(cell);
            out.push_str(&pad);
            out.push('|');
        }
        out
    }

    /// A horizontal border such as `+---+---+`.
    fn border_line(&self, widths: &[usize], corner: char, fill: char) -> String {
        let mut out = String::new();
        out.push(corner);
        for width in widths {
            let span = width.saturating_add(self.padding.saturating_mul(2));
            for _ in 0..span {
                out.push(fill);
            }
            out.push(corner);
        }
        out
    }

    /// Renders the plain style into `lines`.
    fn render_plain(&self, widths: &[usize], lines: &mut Vec<String>) {
        let gap = " ".repeat(self.padding.saturating_mul(2).max(1));
        if self.show_header {
            for line in self.expand_row(&self.header_cells(), widths) {
                lines.push(trim_end_spaces(&line.join(&gap)));
            }
            let rule: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
            lines.push(rule.join(&gap));
        }
        for row in &self.rows {
            for line in self.expand_row(row, widths) {
                lines.push(trim_end_spaces(&line.join(&gap)));
            }
        }
    }

    /// Renders the markdown style into `lines`.
    fn render_markdown(&self, widths: &[usize], lines: &mut Vec<String>) {
        let header = if self.show_header {
            self.header_cells()
        } else {
            vec![String::new(); widths.len()]
        };
        for line in self.expand_row(&header, widths) {
            lines.push(self.boxed_line(&line));
        }
        // Separator row encodes alignment: :---, :---:, ---:.
        let pad = " ".repeat(self.padding);
        let mut separator = String::from("|");
        for (index, width) in widths.iter().enumerate() {
            let alignment = self
                .columns
                .get(index)
                .map_or(Alignment::Left, |c| c.alignment);
            separator.push_str(&pad);
            separator.push_str(&markdown_rule(*width, alignment));
            separator.push_str(&pad);
            separator.push('|');
        }
        lines.push(separator);
        for row in &self.rows {
            for line in self.expand_row(row, widths) {
                lines.push(self.boxed_line(&line));
            }
        }
    }
}

/// Convenience one-shot formatter: headers plus rows, boxed style.
pub fn format_table<I, S, R, C>(headers: I, rows: R) -> String
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    R: IntoIterator<Item = C>,
    C: IntoIterator<Item = S>,
{
    let mut table = Table::new(headers);
    for row in rows {
        table.add_row(row);
    }
    table.render()
}

/// Terminal column width of `text`.
///
/// Counts wide characters (CJK ideographs, fullwidth forms, Hangul,
/// common emoji blocks) as 2, combining marks and control characters
/// as 0, a tab as 4, and everything else as 1. This is an
/// approximation of `unicode-width`, good enough for CLI alignment.
pub fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// Terminal column width of a single character; see [`display_width`].
pub fn char_width(ch: char) -> usize {
    let code = ch as u32;
    if ch == '\t' {
        return 4;
    }
    if code < 0x20 || (0x7f..0xa0).contains(&code) {
        return 0;
    }
    // Combining diacritical marks and zero-width joiner / space.
    if (0x0300..=0x036f).contains(&code) || code == 0x200b || code == 0x200d {
        return 0;
    }
    if is_wide(code) {
        2
    } else {
        1
    }
}

/// True for code points that occupy two terminal columns.
pub fn is_wide(code: u32) -> bool {
    matches!(
        code,
        0x1100..=0x115f   // Hangul Jamo
        | 0x2e80..=0x303e // CJK radicals, ideographic description
        | 0x3041..=0x33ff // Hiragana, Katakana, CJK compat
        | 0x3400..=0x4dbf // CJK extension A
        | 0x4e00..=0x9fff // CJK unified ideographs
        | 0xa000..=0xa4cf // Yi
        | 0xac00..=0xd7a3 // Hangul syllables
        | 0xf900..=0xfaff // CJK compatibility ideographs
        | 0xfe30..=0xfe6f // CJK compatibility forms
        | 0xff00..=0xff60 // Fullwidth forms
        | 0xffe0..=0xffe6 // Fullwidth signs
        | 0x1f300..=0x1f64f // Misc symbols, pictographs, emoticons
        | 0x1f900..=0x1f9ff // Supplemental symbols
        | 0x20000..=0x2fffd // CJK extension B and beyond
        | 0x30000..=0x3fffd
    )
}

/// Pads `text` with spaces to exactly `width` terminal columns
/// according to `alignment`. Text already at or over `width` is
/// returned unchanged (callers wrap/truncate first if needed).
pub fn pad_text(text: &str, width: usize, alignment: Alignment) -> String {
    let current = display_width(text);
    if current >= width {
        return text.to_string();
    }
    let missing = width - current;
    match alignment {
        Alignment::Left => format!("{text}{}", " ".repeat(missing)),
        Alignment::Right => format!("{}{text}", " ".repeat(missing)),
        Alignment::Center => {
            let left = missing / 2;
            let right = missing - left;
            format!("{}{text}{}", " ".repeat(left), " ".repeat(right))
        }
    }
}

/// Truncates `text` to at most `width` terminal columns, replacing
/// the tail with `...` when anything was cut and `width` allows it.
/// Never splits a character; a wide character that would straddle
/// the boundary is dropped and replaced by a space.
pub fn truncate_text(text: &str, width: usize) -> String {
    if display_width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    if width <= 3 {
        return ".".repeat(width);
    }
    let budget = width - 3;
    let mut out = String::new();
    let mut used = 0_usize;
    for ch in text.chars() {
        let w = char_width(ch);
        if used.saturating_add(w) > budget {
            break;
        }
        out.push(ch);
        used = used.saturating_add(w);
    }
    while used < budget {
        out.push(' ');
        used += 1;
    }
    out.push_str("...");
    out
}

/// Word-wraps `text` to lines of at most `width` terminal columns.
///
/// Words longer than `width` are hard-split. Runs of spaces collapse
/// to a single separator. Empty input yields one empty line, and a
/// `width` of 0 is treated as 1, so this never loops forever.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_width = 0_usize;
    for word in text.split_whitespace() {
        // Hard-split words that cannot fit on a line of their own.
        let mut rest = word;
        while display_width(rest) > width {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current_width = 0;
            }
            let (head, tail) = split_at_width(rest, width);
            lines.push(head.to_string());
            rest = tail;
        }
        let word_width = display_width(rest);
        if current.is_empty() {
            current.push_str(rest);
            current_width = word_width;
        } else if current_width.saturating_add(1).saturating_add(word_width) <= width {
            current.push(' ');
            current.push_str(rest);
            current_width = current_width.saturating_add(1).saturating_add(word_width);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(rest);
            current_width = word_width;
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

/// Splits `text` into the longest prefix fitting in `width` columns
/// and the remainder. The prefix is never empty when `text` is not,
/// even if its first character is wider than `width`.
pub fn split_at_width(text: &str, width: usize) -> (&str, &str) {
    let mut used = 0_usize;
    for (index, ch) in text.char_indices() {
        let w = char_width(ch);
        if used.saturating_add(w) > width && index > 0 {
            return text.split_at(index);
        }
        used = used.saturating_add(w);
    }
    (text, "")
}

/// Markdown separator cell for `width` and `alignment`,
/// e.g. `---`, `:--`, `--:`, or `:-:` (minimum width 3).
pub fn markdown_rule(width: usize, alignment: Alignment) -> String {
    let width = width.max(3);
    match alignment {
        Alignment::Left => "-".repeat(width),
        Alignment::Right => format!("{}:", "-".repeat(width - 1)),
        Alignment::Center => format!(":{}:", "-".repeat(width - 2)),
    }
}

/// Removes trailing spaces (used so plain-style lines have no
/// invisible trailing padding).
pub fn trim_end_spaces(text: &str) -> String {
    text.trim_end_matches(' ').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxed_table_aligns_columns() {
        let mut table = Table::new(["Symbol", "Price"]);
        table.set_alignment(1, Alignment::Right);
        table.add_row(["BTCUSDT", "67000.5"]);
        table.add_row(["ETH", "3500"]);
        let rendered = table.render();
        let expected = "\
+---------+---------+
| Symbol  |   Price |
+---------+---------+
| BTCUSDT | 67000.5 |
| ETH     |    3500 |
+---------+---------+";
        assert_eq!(rendered, expected);
    }

    #[test]
    fn plain_and_markdown_styles() {
        let mut table = Table::new(["Name", "Qty"]).with_style(TableStyle::Plain);
        table.set_alignment(1, Alignment::Right);
        table.add_row(["apples", "12"]);
        table.add_row(["figs", "3"]);
        assert_eq!(
            table.render(),
            "Name    Qty\n------  ---\napples   12\nfigs      3"
        );

        let mut md = Table::new(["Name", "Qty"]).with_style(TableStyle::Markdown);
        md.set_alignment(1, Alignment::Right);
        md.add_row(["apples", "12"]);
        let lines = md.render_lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "| Name   | Qty |");
        assert_eq!(lines[1], "| ------ | --: |");
        assert_eq!(lines[2], "| apples |  12 |");
    }

    #[test]
    fn empty_and_ragged_inputs_do_not_panic() {
        // No columns at all.
        let empty = Table::default();
        assert!(empty.is_empty());
        assert_eq!(empty.render(), "");
        let mut messaged = Table::default();
        messaged.empty_message = "(no data)".to_string();
        assert_eq!(messaged.render(), "(no data)");

        // Headers but no rows: header plus borders only.
        let headers_only = Table::new(["A", "B"]);
        assert_eq!(headers_only.render_lines().len(), 4);

        // Ragged rows: short padded, long truncated.
        let mut ragged = Table::new(["A", "B"]);
        ragged.add_row(["only"]);
        ragged.add_row(["x", "y", "surplus"]);
        ragged.add_row(Vec::<String>::new());
        let rendered = ragged.render();
        assert!(rendered.contains("| only |   |"));
        assert!(rendered.contains("| x    | y |"));
        assert!(!rendered.contains("surplus"));
    }

    #[test]
    fn multiline_cells_expand_row_height() {
        let mut table = Table::new(["Key", "Note"]);
        table.add_row(["k1", "first\nsecond line"]);
        let lines = table.render_lines();
        // border, header, border, two body lines, border.
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[3], "| k1  | first       |");
        assert_eq!(lines[4], "|     | second line |");
    }

    #[test]
    fn max_width_wraps_or_truncates() {
        let columns = vec![
            Column::new("Item"),
            Column::new("Description").with_max_width(10),
        ];
        let mut wrapped = Table::with_columns(columns.clone());
        wrapped.add_row(["x", "the quick brown fox"]);
        let rendered = wrapped.render();
        assert!(rendered.contains("| the quick  |"));
        assert!(rendered.contains("| brown fox  |"));

        let mut truncated = Table::with_columns(columns).with_wrap(false);
        truncated.add_row(["x", "the quick brown fox"]);
        let rendered = truncated.render();
        assert!(rendered.contains("| the qui... |"));
        assert_eq!(truncate_text("hello world", 8), "hello...");
        assert_eq!(truncate_text("hi", 8), "hi");
        assert_eq!(truncate_text("hello", 0), "");
        assert_eq!(truncate_text("hello", 2), "..");
    }

    #[test]
    fn width_and_padding_helpers() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width(""), 0);
        assert_eq!(display_width("你好"), 4); // two wide chars
        assert_eq!(display_width("e\u{301}"), 1); // combining accent
        assert_eq!(pad_text("ab", 5, Alignment::Left), "ab   ");
        assert_eq!(pad_text("ab", 5, Alignment::Right), "   ab");
        assert_eq!(pad_text("ab", 5, Alignment::Center), " ab  ");
        assert_eq!(pad_text("abcdef", 3, Alignment::Left), "abcdef");
        assert_eq!(markdown_rule(5, Alignment::Center), ":---:");
        assert_eq!(markdown_rule(1, Alignment::Right), "--:");
    }

    #[test]
    fn wrap_text_edge_cases() {
        assert_eq!(wrap_text("", 10), vec![String::new()]);
        assert_eq!(wrap_text("one two three", 7), vec!["one two", "three"]);
        // A word longer than the width is hard-split.
        assert_eq!(wrap_text("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
        // Zero width is clamped instead of looping forever.
        assert_eq!(wrap_text("ab", 0), vec!["a", "b"]);
        let (head, tail) = split_at_width("你好世界", 5);
        assert_eq!(head, "你好");
        assert_eq!(tail, "世界");
    }

    #[test]
    fn format_table_convenience_and_min_width() {
        let rendered = format_table(["A"], [["1"], ["22"]]);
        assert_eq!(
            rendered,
            "+----+\n| A  |\n+----+\n| 1  |\n| 22 |\n+----+"
        );
        let columns = vec![Column::new("A").with_min_width(6)];
        let mut table = Table::with_columns(columns);
        table.add_row(["x"]);
        assert_eq!(table.column_widths(), vec![6]);
        assert_eq!(table.column_count(), 1);
        assert_eq!(table.row_count(), 1);
    }
}
