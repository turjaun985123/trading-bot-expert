//! Watchlist model for the GUI: add, remove, pin, reorder, and sort symbols.
//!
//! This module is a self-contained, market-agnostic data model. It performs
//! no network calls, holds no credentials, and makes no trading decisions.
//! Symbols are stored normalized (trimmed and upper-cased) so that lookups
//! from GUI text fields behave consistently regardless of user casing.

/// Default maximum number of entries a watchlist may hold.
pub const DEFAULT_MAX_ENTRIES: usize = 200;

/// Maximum accepted symbol length after normalization.
pub const MAX_SYMBOL_LEN: usize = 20;

/// Minimum accepted symbol length after normalization.
pub const MIN_SYMBOL_LEN: usize = 2;

/// Errors returned by watchlist mutations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchlistError {
    /// The supplied symbol was empty or only whitespace.
    EmptySymbol,
    /// The symbol contained characters other than ASCII letters/digits,
    /// or its length was outside the accepted range.
    InvalidSymbol(String),
    /// The symbol is already present in the watchlist.
    DuplicateSymbol(String),
    /// The watchlist has reached its configured capacity.
    Full { max_entries: usize },
    /// The symbol is not present in the watchlist.
    NotFound(String),
    /// A price or percentage value was negative, NaN, or infinite.
    InvalidValue,
}

/// Sort orders supported by [`Watchlist::sort_by`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    /// Alphabetical by symbol, ascending.
    #[default]
    SymbolAsc,
    /// Alphabetical by symbol, descending.
    SymbolDesc,
    /// Oldest added first.
    AddedOldest,
    /// Most recently added first.
    AddedNewest,
    /// Pinned entries first, then alphabetical.
    PinnedFirst,
    /// Highest last price first; entries without a price go last.
    PriceDesc,
    /// Largest percentage change first; entries without one go last.
    ChangeDesc,
    /// Smallest percentage change first; entries without one go last.
    ChangeAsc,
}

/// One row in the watchlist.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchlistEntry {
    /// Normalized symbol, e.g. `BTCUSDT`.
    pub symbol: String,
    /// Free-form user note, possibly empty.
    pub note: String,
    /// Caller-supplied timestamp (milliseconds) when the entry was added.
    pub added_at_ms: u64,
    /// Whether the user pinned this entry to the top.
    pub pinned: bool,
    /// Last observed price, if any quote has been applied.
    pub last_price: Option<f64>,
    /// Last observed percentage change, if any quote has been applied.
    pub change_pct: Option<f64>,
}

impl WatchlistEntry {
    /// Creates an entry with no quote data and `pinned == false`.
    pub fn new(symbol: String, note: String, added_at_ms: u64) -> Self {
        Self {
            symbol,
            note,
            added_at_ms,
            pinned: false,
            last_price: None,
            change_pct: None,
        }
    }

    /// Returns `true` once at least one quote has been applied.
    pub fn has_quote(&self) -> bool {
        self.last_price.is_some()
    }
}

/// Normalizes a raw symbol: trims surrounding whitespace and upper-cases it.
///
/// Returns an error for empty input, out-of-range length, or characters
/// other than ASCII letters and digits.
pub fn normalize_symbol(raw: &str) -> Result<String, WatchlistError> {
    let normalized = raw.trim().to_ascii_uppercase();
    if normalized.is_empty() {
        return Err(WatchlistError::EmptySymbol);
    }
    let valid_len = (MIN_SYMBOL_LEN..=MAX_SYMBOL_LEN).contains(&normalized.len());
    let valid_chars = normalized.bytes().all(|b| b.is_ascii_alphanumeric());
    if !valid_len || !valid_chars {
        return Err(WatchlistError::InvalidSymbol(normalized));
    }
    Ok(normalized)
}

/// An ordered collection of watchlist entries with a capacity limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Watchlist {
    /// Entries in their current display order.
    pub entries: Vec<WatchlistEntry>,
    /// Maximum number of entries allowed; `0` means no entries are allowed.
    pub max_entries: usize,
}

impl Default for Watchlist {
    fn default() -> Self {
        Self::new()
    }
}

impl Watchlist {
    /// Creates an empty watchlist with [`DEFAULT_MAX_ENTRIES`] capacity.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }

    /// Creates an empty watchlist with an explicit capacity limit.
    pub fn with_max_entries(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries,
        }
    }

    /// Number of entries currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns `true` when no further entries can be added.
    pub fn is_full(&self) -> bool {
        self.entries.len() >= self.max_entries
    }

    /// Number of pinned entries.
    pub fn pinned_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.pinned).count()
    }

    /// Finds the index of a symbol, normalizing the input first.
    ///
    /// Invalid symbols simply yield `None` instead of an error, which suits
    /// lookup-as-you-type GUI fields.
    pub fn index_of(&self, raw_symbol: &str) -> Option<usize> {
        let symbol = normalize_symbol(raw_symbol).ok()?;
        self.entries.iter().position(|entry| entry.symbol == symbol)
    }

    /// Returns `true` when the (normalized) symbol is present.
    pub fn contains(&self, raw_symbol: &str) -> bool {
        self.index_of(raw_symbol).is_some()
    }

    /// Borrows the entry for a symbol, if present.
    pub fn get(&self, raw_symbol: &str) -> Option<&WatchlistEntry> {
        let index = self.index_of(raw_symbol)?;
        self.entries.get(index)
    }

    /// Adds a symbol with an optional note and returns its index.
    ///
    /// Fails on an invalid symbol, a duplicate, or a full watchlist.
    pub fn add(
        &mut self,
        raw_symbol: &str,
        note: &str,
        added_at_ms: u64,
    ) -> Result<usize, WatchlistError> {
        let symbol = normalize_symbol(raw_symbol)?;
        if self.entries.iter().any(|entry| entry.symbol == symbol) {
            return Err(WatchlistError::DuplicateSymbol(symbol));
        }
        if self.is_full() {
            return Err(WatchlistError::Full {
                max_entries: self.max_entries,
            });
        }
        self.entries.push(WatchlistEntry::new(
            symbol,
            note.trim().to_string(),
            added_at_ms,
        ));
        Ok(self.entries.len() - 1)
    }

    /// Removes a symbol, returning the removed entry when it existed.
    pub fn remove(&mut self, raw_symbol: &str) -> Option<WatchlistEntry> {
        let index = self.index_of(raw_symbol)?;
        Some(self.entries.remove(index))
    }

    /// Removes the entry at `index`, returning it when in bounds.
    pub fn remove_at(&mut self, index: usize) -> Option<WatchlistEntry> {
        if index >= self.entries.len() {
            return None;
        }
        Some(self.entries.remove(index))
    }

    /// Removes every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Sets or clears the pinned flag for a symbol.
    pub fn set_pinned(&mut self, raw_symbol: &str, pinned: bool) -> Result<(), WatchlistError> {
        let symbol = normalize_symbol(raw_symbol)?;
        match self.entries.iter_mut().find(|entry| entry.symbol == symbol) {
            Some(entry) => {
                entry.pinned = pinned;
                Ok(())
            }
            None => Err(WatchlistError::NotFound(symbol)),
        }
    }

    /// Flips the pinned flag for a symbol and returns the new value.
    pub fn toggle_pinned(&mut self, raw_symbol: &str) -> Result<bool, WatchlistError> {
        let symbol = normalize_symbol(raw_symbol)?;
        match self.entries.iter_mut().find(|entry| entry.symbol == symbol) {
            Some(entry) => {
                entry.pinned = !entry.pinned;
                Ok(entry.pinned)
            }
            None => Err(WatchlistError::NotFound(symbol)),
        }
    }

    /// Replaces the note attached to a symbol.
    pub fn set_note(&mut self, raw_symbol: &str, note: &str) -> Result<(), WatchlistError> {
        let symbol = normalize_symbol(raw_symbol)?;
        match self.entries.iter_mut().find(|entry| entry.symbol == symbol) {
            Some(entry) => {
                entry.note = note.trim().to_string();
                Ok(())
            }
            None => Err(WatchlistError::NotFound(symbol)),
        }
    }

    /// Applies a quote (last price and optional percentage change).
    ///
    /// Prices must be finite and non-negative; a supplied percentage change
    /// must be finite. Passing `None` for the change keeps the previous one.
    pub fn update_quote(
        &mut self,
        raw_symbol: &str,
        last_price: f64,
        change_pct: Option<f64>,
    ) -> Result<(), WatchlistError> {
        if !last_price.is_finite() || last_price < 0.0 {
            return Err(WatchlistError::InvalidValue);
        }
        if let Some(change) = change_pct {
            if !change.is_finite() {
                return Err(WatchlistError::InvalidValue);
            }
        }
        let symbol = normalize_symbol(raw_symbol)?;
        match self.entries.iter_mut().find(|entry| entry.symbol == symbol) {
            Some(entry) => {
                entry.last_price = Some(last_price);
                if change_pct.is_some() {
                    entry.change_pct = change_pct;
                }
                Ok(())
            }
            None => Err(WatchlistError::NotFound(symbol)),
        }
    }

    /// Moves an entry one position toward the front.
    ///
    /// Returns `true` when the entry actually moved; moving the first entry
    /// or an unknown symbol returns `false` without panicking.
    pub fn move_up(&mut self, raw_symbol: &str) -> bool {
        match self.index_of(raw_symbol) {
            Some(index) if index > 0 => {
                self.entries.swap(index, index - 1);
                true
            }
            _ => false,
        }
    }

    /// Moves an entry one position toward the back.
    ///
    /// Returns `true` when the entry actually moved; moving the last entry
    /// or an unknown symbol returns `false` without panicking.
    pub fn move_down(&mut self, raw_symbol: &str) -> bool {
        match self.index_of(raw_symbol) {
            Some(index) if index + 1 < self.entries.len() => {
                self.entries.swap(index, index + 1);
                true
            }
            _ => false,
        }
    }

    /// Sorts entries in place according to `key`.
    ///
    /// The sort is stable, and symbol order breaks ties so the result is
    /// deterministic for the GUI.
    pub fn sort_by(&mut self, key: SortKey) {
        self.entries.sort_by(|a, b| {
            let primary = match key {
                SortKey::SymbolAsc => a.symbol.cmp(&b.symbol),
                SortKey::SymbolDesc => b.symbol.cmp(&a.symbol),
                SortKey::AddedOldest => a.added_at_ms.cmp(&b.added_at_ms),
                SortKey::AddedNewest => b.added_at_ms.cmp(&a.added_at_ms),
                SortKey::PinnedFirst => b.pinned.cmp(&a.pinned),
                SortKey::PriceDesc => compare_optional_desc(a.last_price, b.last_price),
                SortKey::ChangeDesc => compare_optional_desc(a.change_pct, b.change_pct),
                SortKey::ChangeAsc => compare_optional_asc(a.change_pct, b.change_pct),
            };
            primary.then_with(|| a.symbol.cmp(&b.symbol))
        });
    }

    /// Symbols in current display order.
    pub fn symbols(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.symbol.clone())
            .collect()
    }

    /// Entries whose symbol or note contains `query` (case-insensitive).
    ///
    /// An empty or whitespace-only query matches every entry.
    pub fn filter_contains(&self, query: &str) -> Vec<&WatchlistEntry> {
        let needle = query.trim().to_ascii_uppercase();
        if needle.is_empty() {
            return self.entries.iter().collect();
        }
        self.entries
            .iter()
            .filter(|entry| {
                entry.symbol.contains(&needle) || entry.note.to_ascii_uppercase().contains(&needle)
            })
            .collect()
    }
}

/// Compares optional floats descending, placing `None` last.
pub fn compare_optional_desc(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(x), Some(y)) => y.total_cmp(&x),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

/// Compares optional floats ascending, placing `None` last.
pub fn compare_optional_asc(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Watchlist {
        let mut list = Watchlist::new();
        list.add("ethusdt", "second", 200).expect("add eth");
        list.add(" BTCUSDT ", "first", 100).expect("add btc");
        list.add("SOLUSDT", "", 300).expect("add sol");
        list
    }

    #[test]
    fn add_normalizes_and_rejects_duplicates_and_invalid() {
        let mut list = sample();
        assert_eq!(list.len(), 3);
        assert!(list.contains("btcusdt"));
        assert_eq!(list.get(" BTCUSDT").map(|e| e.note.as_str()), Some("first"));
        assert_eq!(
            list.add("btcusdt", "", 400),
            Err(WatchlistError::DuplicateSymbol("BTCUSDT".to_string()))
        );
        assert_eq!(list.add("  ", "", 400), Err(WatchlistError::EmptySymbol));
        assert!(matches!(
            list.add("BTC/USDT", "", 400),
            Err(WatchlistError::InvalidSymbol(_))
        ));
        assert!(matches!(
            list.add("A", "", 400),
            Err(WatchlistError::InvalidSymbol(_))
        ));
    }

    #[test]
    fn remove_and_capacity_limits_are_safe() {
        let mut list = Watchlist::with_max_entries(2);
        assert!(list.is_empty());
        list.add("BTCUSDT", "", 1).expect("add btc");
        list.add("ETHUSDT", "", 2).expect("add eth");
        assert!(list.is_full());
        assert_eq!(
            list.add("SOLUSDT", "", 3),
            Err(WatchlistError::Full { max_entries: 2 })
        );
        let removed = list.remove(" btcusdt ").expect("removed btc");
        assert_eq!(removed.symbol, "BTCUSDT");
        assert!(list.remove("BTCUSDT").is_none());
        assert!(list.remove_at(99).is_none());
        assert_eq!(
            list.remove_at(0).map(|e| e.symbol),
            Some("ETHUSDT".to_string())
        );
        assert!(list.is_empty());
        list.clear();
        assert!(list.is_empty());
    }

    #[test]
    fn sort_orders_are_deterministic_with_quotes_and_pins() {
        let mut list = sample();
        list.update_quote("BTCUSDT", 100.0, Some(2.5))
            .expect("btc quote");
        list.update_quote("ETHUSDT", 50.0, Some(-1.0))
            .expect("eth quote");
        // SOLUSDT intentionally has no quote and must sort last by price.

        list.sort_by(SortKey::SymbolAsc);
        assert_eq!(list.symbols(), vec!["BTCUSDT", "ETHUSDT", "SOLUSDT"]);

        list.sort_by(SortKey::AddedNewest);
        assert_eq!(list.symbols(), vec!["SOLUSDT", "ETHUSDT", "BTCUSDT"]);

        list.sort_by(SortKey::PriceDesc);
        assert_eq!(list.symbols(), vec!["BTCUSDT", "ETHUSDT", "SOLUSDT"]);

        list.sort_by(SortKey::ChangeAsc);
        assert_eq!(list.symbols(), vec!["ETHUSDT", "BTCUSDT", "SOLUSDT"]);

        list.set_pinned("SOLUSDT", true).expect("pin sol");
        list.sort_by(SortKey::PinnedFirst);
        assert_eq!(list.symbols(), vec!["SOLUSDT", "BTCUSDT", "ETHUSDT"]);
        assert_eq!(list.pinned_count(), 1);
    }

    #[test]
    fn quote_validation_move_and_filter_behave() {
        let mut list = sample();
        assert_eq!(
            list.update_quote("BTCUSDT", -1.0, None),
            Err(WatchlistError::InvalidValue)
        );
        assert_eq!(
            list.update_quote("BTCUSDT", f64::NAN, None),
            Err(WatchlistError::InvalidValue)
        );
        assert_eq!(
            list.update_quote("DOGEUSDT", 1.0, None),
            Err(WatchlistError::NotFound("DOGEUSDT".to_string()))
        );
        list.update_quote("BTCUSDT", 123.25, Some(0.5))
            .expect("quote");
        let price = list
            .get("BTCUSDT")
            .and_then(|e| e.last_price)
            .expect("price");
        assert!((price - 123.25).abs() < 1e-9);
        assert!(list.get("BTCUSDT").expect("entry").has_quote());

        // Insertion order: ETHUSDT, BTCUSDT, SOLUSDT.
        assert!(!list.move_up("ETHUSDT"));
        assert!(list.move_up("SOLUSDT"));
        assert_eq!(list.symbols(), vec!["ETHUSDT", "SOLUSDT", "BTCUSDT"]);
        assert!(!list.move_down("BTCUSDT"));
        assert!(!list.move_down("UNKNOWN1"));

        assert_eq!(list.filter_contains("").len(), 3);
        assert_eq!(list.filter_contains("usdt").len(), 3);
        assert_eq!(list.filter_contains("second").len(), 1);
        assert!(list.filter_contains("zzz").is_empty());

        assert_eq!(list.toggle_pinned("ETHUSDT"), Ok(true));
        assert_eq!(list.toggle_pinned("ETHUSDT"), Ok(false));
        list.set_note("ETHUSDT", "  watching  ").expect("note");
        assert_eq!(
            list.get("ETHUSDT").map(|e| e.note.as_str()),
            Some("watching")
        );
    }
}
