//! Replay playback state for the GUI: cursor, playing flag, speed, and
//! step forward/back over a fixed number of bars (candles).
//!
//! This module is pure logic. It performs no network or file I/O, holds no
//! credentials, and knows nothing about any exchange or strategy; the GUI
//! feeds it a bar count and elapsed time, and reads back how many bars to
//! reveal. That makes the same state usable for any replayed series.
//!
//! Cursor semantics: `cursor` is the number of bars currently revealed, in
//! `0..=total`. A cursor of `0` reveals nothing (before the first bar),
//! a cursor of `total` reveals everything, and the most recently revealed
//! bar is at index `cursor - 1`. Every operation clamps or saturates, so
//! empty series, huge steps, and non-finite rates never panic.

use std::fmt;

/// Default playback rate at normal speed, in bars per second.
pub const DEFAULT_BASE_BARS_PER_SECOND: f64 = 2.0;

/// Slowest accepted base rate, in bars per second.
pub const MIN_BASE_BARS_PER_SECOND: f64 = 0.1;

/// Fastest accepted base rate, in bars per second.
pub const MAX_BASE_BARS_PER_SECOND: f64 = 60.0;

/// Playback speed multiplier relative to the base rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum PlaybackSpeed {
    /// One quarter of the base rate.
    Quarter,
    /// Half of the base rate.
    Half,
    /// The base rate itself.
    #[default]
    Normal,
    /// Twice the base rate.
    Double,
    /// Four times the base rate.
    Quadruple,
    /// Eight times the base rate.
    EightTimes,
    /// Sixteen times the base rate.
    SixteenTimes,
}

impl PlaybackSpeed {
    /// All speeds in ascending order, slowest first.
    pub fn all() -> [Self; 7] {
        [
            Self::Quarter,
            Self::Half,
            Self::Normal,
            Self::Double,
            Self::Quadruple,
            Self::EightTimes,
            Self::SixteenTimes,
        ]
    }

    /// Multiplier applied to the base rate.
    pub fn multiplier(self) -> f64 {
        match self {
            Self::Quarter => 0.25,
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::Double => 2.0,
            Self::Quadruple => 4.0,
            Self::EightTimes => 8.0,
            Self::SixteenTimes => 16.0,
        }
    }

    /// Short label for a speed selector, e.g. `"2x"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "0.25x",
            Self::Half => "0.5x",
            Self::Normal => "1x",
            Self::Double => "2x",
            Self::Quadruple => "4x",
            Self::EightTimes => "8x",
            Self::SixteenTimes => "16x",
        }
    }

    /// Position in [`PlaybackSpeed::all`], from `0` (slowest) to `6`.
    pub fn index(self) -> usize {
        match self {
            Self::Quarter => 0,
            Self::Half => 1,
            Self::Normal => 2,
            Self::Double => 3,
            Self::Quadruple => 4,
            Self::EightTimes => 5,
            Self::SixteenTimes => 6,
        }
    }

    /// Speed at `index` in [`PlaybackSpeed::all`], or `None` out of range.
    pub fn from_index(index: usize) -> Option<Self> {
        Self::all().get(index).copied()
    }

    /// Next faster speed, saturating at the fastest.
    pub fn faster(self) -> Self {
        Self::from_index(self.index().saturating_add(1)).unwrap_or(self)
    }

    /// Next slower speed, saturating at the slowest.
    pub fn slower(self) -> Self {
        match self.index().checked_sub(1) {
            Some(index) => Self::from_index(index).unwrap_or(self),
            None => self,
        }
    }

    /// Whether this is the unmodified base rate.
    pub fn is_normal(self) -> bool {
        self == Self::Normal
    }
}

impl fmt::Display for PlaybackSpeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Direction playback moves the cursor when ticking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlayDirection {
    /// Reveal more bars over time.
    #[default]
    Forward,
    /// Hide bars again over time, rewinding the replay.
    Reverse,
}

impl PlayDirection {
    /// Short label for a direction toggle.
    pub fn label(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Reverse => "Reverse",
        }
    }

    /// The opposite direction.
    pub fn toggled(self) -> Self {
        match self {
            Self::Forward => Self::Reverse,
            Self::Reverse => Self::Forward,
        }
    }

    /// Signed cursor delta of one step in this direction: `1` or `-1`.
    pub fn step_delta(self) -> i64 {
        match self {
            Self::Forward => 1,
            Self::Reverse => -1,
        }
    }
}

impl fmt::Display for PlayDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// What one [`ReplayState::tick`] call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TickOutcome {
    /// Whole bars the cursor moved during this tick.
    pub moved: usize,
    /// Whether playback wrapped around an end while looping.
    pub wrapped: bool,
    /// Whether the cursor now sits at the end (`cursor == total`).
    pub reached_end: bool,
    /// Whether the cursor now sits at the start (`cursor == 0`).
    pub reached_start: bool,
}

/// A point-in-time copy of the replay state, for rendering or logging.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplaySnapshot {
    /// Total bars in the replayed series.
    pub total: usize,
    /// Bars currently revealed, in `0..=total`.
    pub cursor: usize,
    /// Whether playback is running.
    pub playing: bool,
    /// Current speed multiplier selection.
    pub speed: PlaybackSpeed,
    /// Current playback direction.
    pub direction: PlayDirection,
    /// Whether playback wraps at the ends instead of stopping.
    pub looping: bool,
    /// Fraction revealed, in `0.0..=1.0` (`0.0` for an empty series).
    pub progress: f64,
}

/// Clamps a requested base rate to the accepted range.
///
/// Non-finite input (NaN or infinite) falls back to
/// [`DEFAULT_BASE_BARS_PER_SECOND`] rather than poisoning playback math.
pub fn sanitize_base_bars_per_second(rate: f64) -> f64 {
    if rate.is_finite() {
        rate.clamp(MIN_BASE_BARS_PER_SECOND, MAX_BASE_BARS_PER_SECOND)
    } else {
        DEFAULT_BASE_BARS_PER_SECOND
    }
}

/// Playback state for replaying `total` bars in the GUI.
///
/// Construct with [`ReplayState::new`], drive with
/// [`ReplayState::play`]/[`ReplayState::pause`], manual
/// [`ReplayState::step_forward`]/[`ReplayState::step_back`], and periodic
/// [`ReplayState::tick`] calls carrying elapsed wall-clock time.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayState {
    total: usize,
    cursor: usize,
    playing: bool,
    speed: PlaybackSpeed,
    direction: PlayDirection,
    looping: bool,
    base_bars_per_second: f64,
    /// Fractional bar accumulated toward the next whole-bar move.
    carry: f64,
}

impl Default for ReplayState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl ReplayState {
    /// Creates a paused replay over `total` bars, cursor at the start,
    /// normal speed, forward direction, looping off.
    pub fn new(total: usize) -> Self {
        Self {
            total,
            cursor: 0,
            playing: false,
            speed: PlaybackSpeed::Normal,
            direction: PlayDirection::Forward,
            looping: false,
            base_bars_per_second: DEFAULT_BASE_BARS_PER_SECOND,
            carry: 0.0,
        }
    }

    /// Creates a replay with an explicit speed and base rate. The base
    /// rate is sanitized with [`sanitize_base_bars_per_second`].
    pub fn with_speed(total: usize, speed: PlaybackSpeed, base_bars_per_second: f64) -> Self {
        let mut state = Self::new(total);
        state.speed = speed;
        state.base_bars_per_second = sanitize_base_bars_per_second(base_bars_per_second);
        state
    }

    /// Total bars in the replayed series.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Bars currently revealed, in `0..=total`.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Bars currently revealed; alias of [`ReplayState::cursor`] phrased
    /// for chart code that slices `bars[..visible_count]`.
    pub fn visible_count(&self) -> usize {
        self.cursor
    }

    /// Index of the most recently revealed bar, or `None` when nothing is
    /// revealed yet.
    pub fn current_index(&self) -> Option<usize> {
        self.cursor.checked_sub(1)
    }

    /// Whether the series has no bars at all.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// Whether playback is running.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Whether playback is paused (the inverse of
    /// [`ReplayState::is_playing`]).
    pub fn is_paused(&self) -> bool {
        !self.playing
    }

    /// Current speed selection.
    pub fn speed(&self) -> PlaybackSpeed {
        self.speed
    }

    /// Current playback direction.
    pub fn direction(&self) -> PlayDirection {
        self.direction
    }

    /// Whether playback wraps at the ends instead of stopping.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Base rate in bars per second, before the speed multiplier.
    pub fn base_bars_per_second(&self) -> f64 {
        self.base_bars_per_second
    }

    /// Effective rate in bars per second: base rate times speed.
    pub fn effective_bars_per_second(&self) -> f64 {
        self.base_bars_per_second * self.speed.multiplier()
    }

    /// Milliseconds between whole-bar moves at the effective rate.
    pub fn interval_ms_per_bar(&self) -> f64 {
        1_000.0 / self.effective_bars_per_second()
    }

    /// Whether nothing is revealed yet.
    pub fn is_at_start(&self) -> bool {
        self.cursor == 0
    }

    /// Whether every bar is revealed. True for an empty series.
    pub fn is_at_end(&self) -> bool {
        self.cursor >= self.total
    }

    /// Bars not yet revealed.
    pub fn remaining(&self) -> usize {
        self.total.saturating_sub(self.cursor)
    }

    /// Fraction revealed, in `0.0..=1.0`; `0.0` for an empty series.
    pub fn progress(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.cursor as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }

    /// Percentage revealed, in `0.0..=100.0`.
    pub fn progress_percent(&self) -> f64 {
        self.progress() * 100.0
    }

    /// Short status word for the transport controls: `"Empty"`,
    /// `"Playing"`, `"Finished"`, or `"Paused"`.
    pub fn status_label(&self) -> &'static str {
        if self.is_empty() {
            "Empty"
        } else if self.playing {
            "Playing"
        } else if self.direction == PlayDirection::Forward && self.is_at_end() {
            "Finished"
        } else {
            "Paused"
        }
    }

    /// Position readout such as `"42 / 100"` for a progress label.
    pub fn position_label(&self) -> String {
        let cursor = self.cursor;
        let total = self.total;
        format!("{cursor} / {total}")
    }

    /// Point-in-time copy of the state for rendering or logging.
    pub fn snapshot(&self) -> ReplaySnapshot {
        ReplaySnapshot {
            total: self.total,
            cursor: self.cursor,
            playing: self.playing,
            speed: self.speed,
            direction: self.direction,
            looping: self.looping,
            progress: self.progress(),
        }
    }

    /// Starts playback. Returns whether playback is now running.
    ///
    /// Playback refuses to start on an empty series, or at the terminal
    /// end for the current direction when looping is off. With looping
    /// on, starting from the terminal end first wraps to the opposite
    /// end so playback always has somewhere to go.
    pub fn play(&mut self) -> bool {
        if self.is_empty() {
            self.playing = false;
            return false;
        }
        match self.direction {
            PlayDirection::Forward if self.is_at_end() => {
                if self.looping {
                    self.cursor = 0;
                    self.carry = 0.0;
                } else {
                    self.playing = false;
                    return false;
                }
            }
            PlayDirection::Reverse if self.is_at_start() => {
                if self.looping {
                    self.cursor = self.total;
                    self.carry = 0.0;
                } else {
                    self.playing = false;
                    return false;
                }
            }
            _ => {}
        }
        self.playing = true;
        true
    }

    /// Pauses playback, keeping the cursor where it is. The fractional
    /// carry is kept, so resuming does not lose partial-bar progress.
    pub fn pause(&mut self) {
        self.playing = false;
    }

    /// Toggles between playing and paused, returning the new playing
    /// state. Subject to the same refusals as [`ReplayState::play`].
    pub fn toggle_play(&mut self) -> bool {
        if self.playing {
            self.pause();
            false
        } else {
            self.play()
        }
    }

    /// Pauses and returns the cursor to the start.
    pub fn stop(&mut self) {
        self.playing = false;
        self.cursor = 0;
        self.carry = 0.0;
    }

    /// Returns the cursor to the start without changing the playing
    /// state, so a playing replay restarts from the beginning.
    pub fn restart(&mut self) {
        self.cursor = 0;
        self.carry = 0.0;
    }

    /// Moves the cursor to the start. Playback state is unchanged, except
    /// that reverse playback without looping pauses there.
    pub fn jump_to_start(&mut self) {
        self.seek(0);
    }

    /// Reveals every bar and pauses, unless looping is on, in which case
    /// the playing state is left for the next tick to wrap.
    pub fn jump_to_end(&mut self) {
        self.seek(self.total);
    }

    /// Moves the cursor to `cursor`, clamped to `0..=total`, and clears
    /// any fractional carry. If the new position is the terminal end for
    /// the current direction and looping is off, playback pauses.
    pub fn seek(&mut self, cursor: usize) {
        self.cursor = cursor.min(self.total);
        self.carry = 0.0;
        if !self.looping && self.at_terminal_end() {
            self.playing = false;
        }
    }

    /// Reveals bars up to and including `index`, clamped to the series.
    /// Seeking to an index past the end reveals everything.
    pub fn seek_index(&mut self, index: usize) {
        self.seek(index.saturating_add(1));
    }

    /// Seeks to a fraction of the series, clamped to `0.0..=1.0`.
    /// Non-finite input seeks to the start. The cursor is rounded to the
    /// nearest whole bar.
    pub fn seek_fraction(&mut self, fraction: f64) {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cursor = (fraction * self.total as f64).round();
        let cursor = if cursor >= usize::MAX as f64 {
            usize::MAX
        } else {
            cursor as usize
        };
        self.seek(cursor);
    }

    /// Replaces the series length, clamping the cursor into range.
    /// An empty series forces playback to pause.
    pub fn set_total(&mut self, total: usize) {
        self.total = total;
        self.cursor = self.cursor.min(self.total);
        self.carry = 0.0;
        if self.is_empty() || (!self.looping && self.at_terminal_end()) {
            self.playing = false;
        }
    }

    /// Sets the speed selection. Takes effect on the next tick; the
    /// fractional carry is kept.
    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
    }

    /// Steps to the next faster speed, saturating at the fastest, and
    /// returns the resulting speed.
    pub fn speed_up(&mut self) -> PlaybackSpeed {
        self.speed = self.speed.faster();
        self.speed
    }

    /// Steps to the next slower speed, saturating at the slowest, and
    /// returns the resulting speed.
    pub fn speed_down(&mut self) -> PlaybackSpeed {
        self.speed = self.speed.slower();
        self.speed
    }

    /// Sets the playback direction and clears the fractional carry, so
    /// reversing never inherits progress toward the old direction.
    pub fn set_direction(&mut self, direction: PlayDirection) {
        if self.direction != direction {
            self.direction = direction;
            self.carry = 0.0;
        }
    }

    /// Flips the playback direction and returns the new direction.
    pub fn toggle_direction(&mut self) -> PlayDirection {
        self.set_direction(self.direction.toggled());
        self.direction
    }

    /// Enables or disables wrapping at the ends.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Flips looping and returns the new setting.
    pub fn toggle_looping(&mut self) -> bool {
        self.looping = !self.looping;
        self.looping
    }

    /// Sets the base rate, sanitized to the accepted range, and returns
    /// the rate actually stored.
    pub fn set_base_bars_per_second(&mut self, rate: f64) -> f64 {
        self.base_bars_per_second = sanitize_base_bars_per_second(rate);
        self.base_bars_per_second
    }

    /// Manually reveals one more bar. Manual stepping pauses playback.
    /// Returns whether the cursor moved; at the end it stays put unless
    /// looping is on, in which case it wraps to the start.
    pub fn step_forward(&mut self) -> bool {
        self.step_forward_by(1) > 0
    }

    /// Manually hides one bar. Manual stepping pauses playback. Returns
    /// whether the cursor moved; at the start it stays put unless
    /// looping is on, in which case it wraps to the end.
    pub fn step_back(&mut self) -> bool {
        self.step_back_by(1) > 0
    }

    /// Manually reveals up to `bars` more bars and pauses playback.
    /// Without looping the cursor saturates at the end and the return
    /// value is the number of bars actually revealed. With looping the
    /// cursor cycles through all `total + 1` positions and the return
    /// value is `bars` (the steps taken), even if it lands back where
    /// it started.
    pub fn step_forward_by(&mut self, bars: usize) -> usize {
        self.playing = false;
        self.carry = 0.0;
        if self.is_empty() || bars == 0 {
            return 0;
        }
        if self.looping {
            let cycle = self.total as u128 + 1;
            let next = (self.cursor as u128 + bars as u128) % cycle;
            self.cursor = next as usize;
            bars
        } else {
            let moved = bars.min(self.remaining());
            self.cursor = self.cursor.saturating_add(moved);
            moved
        }
    }

    /// Manually hides up to `bars` bars and pauses playback. Mirrors
    /// [`ReplayState::step_forward_by`] toward the start.
    pub fn step_back_by(&mut self, bars: usize) -> usize {
        self.playing = false;
        self.carry = 0.0;
        if self.is_empty() || bars == 0 {
            return 0;
        }
        if self.looping {
            let cycle = self.total as u128 + 1;
            let back = bars as u128 % cycle;
            let next = (self.cursor as u128 + cycle - back) % cycle;
            self.cursor = next as usize;
            bars
        } else {
            let moved = bars.min(self.cursor);
            self.cursor -= moved;
            moved
        }
    }

    /// Advances playback by `elapsed_ms` of wall-clock time.
    ///
    /// Fractional bars accumulate in a carry, so frequent small ticks
    /// move the cursor at the same average rate as infrequent large
    /// ones. Without looping, reaching the terminal end pauses playback
    /// and discards leftover carry; with looping, the cursor wraps.
    /// Ticking while paused or empty moves nothing.
    pub fn tick(&mut self, elapsed_ms: u64) -> TickOutcome {
        let bars = elapsed_ms as f64 / 1_000.0 * self.effective_bars_per_second();
        self.advance_by_bars(bars)
    }

    /// Advances playback by `elapsed_seconds` of wall-clock time.
    /// Negative or non-finite input moves nothing.
    pub fn tick_seconds(&mut self, elapsed_seconds: f64) -> TickOutcome {
        if !elapsed_seconds.is_finite() || elapsed_seconds <= 0.0 {
            return self.idle_outcome();
        }
        self.advance_by_bars(elapsed_seconds * self.effective_bars_per_second())
    }

    /// Whether the cursor is at the end playback is heading toward.
    pub fn at_terminal_end(&self) -> bool {
        match self.direction {
            PlayDirection::Forward => self.is_at_end(),
            PlayDirection::Reverse => self.is_at_start(),
        }
    }

    /// Outcome describing no movement from the current position.
    pub fn idle_outcome(&self) -> TickOutcome {
        TickOutcome {
            moved: 0,
            wrapped: false,
            reached_end: self.is_at_end(),
            reached_start: self.is_at_start(),
        }
    }

    /// Shared tick core: moves by a (possibly fractional) bar count.
    pub fn advance_by_bars(&mut self, bars: f64) -> TickOutcome {
        if !self.playing || self.is_empty() || !bars.is_finite() || bars <= 0.0 {
            return self.idle_outcome();
        }
        let desired = self.carry + bars;
        let whole = desired.floor();
        self.carry = desired - whole;
        let whole = if whole >= usize::MAX as f64 {
            usize::MAX
        } else {
            whole as usize
        };
        if whole == 0 {
            return self.idle_outcome();
        }
        let mut outcome = TickOutcome {
            moved: 0,
            wrapped: false,
            reached_end: false,
            reached_start: false,
        };
        if self.looping {
            let cycle = self.total as u128 + 1;
            let steps = whole as u128;
            outcome.wrapped = match self.direction {
                PlayDirection::Forward => self.cursor as u128 + steps >= cycle,
                PlayDirection::Reverse => steps > self.cursor as u128,
            };
            let next = match self.direction {
                PlayDirection::Forward => (self.cursor as u128 + steps) % cycle,
                PlayDirection::Reverse => (self.cursor as u128 + cycle - steps % cycle) % cycle,
            };
            self.cursor = next as usize;
            outcome.moved = whole;
        } else {
            let room = match self.direction {
                PlayDirection::Forward => self.remaining(),
                PlayDirection::Reverse => self.cursor,
            };
            let moved = whole.min(room);
            match self.direction {
                PlayDirection::Forward => self.cursor = self.cursor.saturating_add(moved),
                PlayDirection::Reverse => self.cursor -= moved,
            }
            outcome.moved = moved;
            if self.at_terminal_end() {
                self.playing = false;
                self.carry = 0.0;
            }
        }
        outcome.reached_end = self.is_at_end();
        outcome.reached_start = self.is_at_start();
        outcome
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

    #[test]
    fn empty_series_is_safe_everywhere() {
        let mut state = ReplayState::new(0);
        assert!(state.is_empty());
        assert!(state.is_at_start());
        assert!(state.is_at_end());
        assert_eq!(state.current_index(), None);
        assert_close(state.progress(), 0.0);
        assert_eq!(state.status_label(), "Empty");
        assert!(!state.play());
        assert!(!state.is_playing());
        assert!(!state.step_forward());
        assert!(!state.step_back());
        assert_eq!(state.step_forward_by(10), 0);
        state.seek(5);
        state.seek_fraction(f64::NAN);
        state.set_looping(true);
        assert!(!state.play());
        assert_eq!(state.tick(10_000).moved, 0);
        assert_eq!(state.cursor(), 0);
    }

    #[test]
    fn stepping_moves_cursor_and_pauses() {
        let mut state = ReplayState::new(3);
        assert!(state.play());
        assert!(state.step_forward());
        assert!(state.is_paused());
        assert_eq!(state.cursor(), 1);
        assert_eq!(state.current_index(), Some(0));
        assert!(state.step_forward());
        assert!(state.step_forward());
        assert!(state.is_at_end());
        assert!(!state.step_forward());
        assert_eq!(state.cursor(), 3);
        assert_eq!(state.status_label(), "Finished");
        assert!(state.step_back());
        assert_eq!(state.cursor(), 2);
        assert_eq!(state.step_back_by(99), 2);
        assert_eq!(state.cursor(), 0);
        assert!(!state.step_back());
        assert_eq!(state.step_forward_by(99), 3);
        assert_eq!(state.remaining(), 0);
    }

    #[test]
    fn seek_clamps_and_fraction_rounds() {
        let mut state = ReplayState::new(10);
        state.seek(4);
        assert_eq!(state.cursor(), 4);
        state.seek(1_000);
        assert_eq!(state.cursor(), 10);
        state.seek_index(2);
        assert_eq!(state.cursor(), 3);
        assert_eq!(state.current_index(), Some(2));
        state.seek_index(usize::MAX);
        assert_eq!(state.cursor(), 10);
        state.seek_fraction(0.25);
        assert_eq!(state.cursor(), 3);
        state.seek_fraction(-1.0);
        assert_eq!(state.cursor(), 0);
        state.seek_fraction(2.0);
        assert_eq!(state.cursor(), 10);
        state.seek_fraction(f64::INFINITY);
        assert_eq!(state.cursor(), 0);
        assert_close(state.progress(), 0.0);
        state.seek(5);
        assert_close(state.progress(), 0.5);
        assert_close(state.progress_percent(), 50.0);
        assert_eq!(state.position_label(), "5 / 10");
    }

    #[test]
    fn speed_ladder_saturates_at_both_ends() {
        let mut state = ReplayState::new(10);
        assert_eq!(state.speed(), PlaybackSpeed::Normal);
        assert_eq!(state.speed_up(), PlaybackSpeed::Double);
        assert_eq!(state.speed_up(), PlaybackSpeed::Quadruple);
        assert_eq!(state.speed_down(), PlaybackSpeed::Double);
        for _ in 0..10 {
            state.speed_up();
        }
        assert_eq!(state.speed(), PlaybackSpeed::SixteenTimes);
        for _ in 0..10 {
            state.speed_down();
        }
        assert_eq!(state.speed(), PlaybackSpeed::Quarter);
        assert_close(PlaybackSpeed::Quarter.multiplier(), 0.25);
        assert_eq!(PlaybackSpeed::Double.label(), "2x");
        assert_eq!(PlaybackSpeed::from_index(2), Some(PlaybackSpeed::Normal));
        assert_eq!(PlaybackSpeed::from_index(7), None);
        assert!(PlaybackSpeed::Normal.is_normal());
        assert_close(state.effective_bars_per_second(), 0.5);
        assert_close(state.interval_ms_per_bar(), 2_000.0);
    }

    #[test]
    fn tick_accumulates_fractional_bars() {
        let mut state = ReplayState::new(100);
        assert_eq!(state.tick(1_000).moved, 0);
        assert!(state.play());
        assert_eq!(state.tick(250).moved, 0);
        assert_eq!(state.cursor(), 0);
        assert_eq!(state.tick(250).moved, 1);
        assert_eq!(state.cursor(), 1);
        state.pause();
        assert_eq!(state.tick(1_000).moved, 0);
        assert!(state.play());
        assert_eq!(state.tick(1_000).moved, 2);
        assert_eq!(state.cursor(), 3);
        state.set_speed(PlaybackSpeed::Double);
        assert_eq!(state.tick_seconds(1.0).moved, 4);
        assert_eq!(state.tick_seconds(-5.0).moved, 0);
        assert_eq!(state.tick_seconds(f64::NAN).moved, 0);
        assert_eq!(state.cursor(), 7);
    }

    #[test]
    fn tick_to_end_pauses_and_play_refuses() {
        let mut state = ReplayState::new(5);
        state.seek(4);
        assert!(state.play());
        let outcome = state.tick(10_000);
        assert_eq!(outcome.moved, 1);
        assert!(outcome.reached_end);
        assert!(!outcome.wrapped);
        assert!(state.is_paused());
        assert_eq!(state.cursor(), 5);
        assert!(!state.play());
        assert!(!state.toggle_play());
        state.restart();
        assert_eq!(state.cursor(), 0);
        assert!(state.toggle_play());
        assert!(state.is_playing());
        assert!(!state.toggle_play());
        assert!(state.is_paused());
    }

    #[test]
    fn looping_tick_wraps_and_keeps_playing() {
        let mut state = ReplayState::new(4);
        state.set_looping(true);
        state.seek(3);
        assert!(state.play());
        let outcome = state.tick(1_500);
        assert_eq!(outcome.moved, 3);
        assert!(outcome.wrapped);
        assert_eq!(state.cursor(), 1);
        assert!(state.is_playing());
        state.jump_to_end();
        assert!(state.is_playing());
        assert!(state.play());
        assert_eq!(state.cursor(), 0);
    }

    #[test]
    fn reverse_playback_rewinds_to_start() {
        let mut state = ReplayState::new(10);
        state.jump_to_end();
        assert!(state.is_paused());
        assert_eq!(state.toggle_direction(), PlayDirection::Reverse);
        assert!(state.play());
        assert_eq!(state.tick(1_000).moved, 2);
        assert_eq!(state.cursor(), 8);
        let outcome = state.tick(60_000);
        assert_eq!(outcome.moved, 8);
        assert!(outcome.reached_start);
        assert!(state.is_paused());
        assert!(!state.play());
        state.set_looping(true);
        assert!(state.play());
        assert_eq!(state.cursor(), 10);
    }

    #[test]
    fn looping_steps_wrap_both_ways() {
        let mut state = ReplayState::new(3);
        state.set_looping(true);
        assert_eq!(state.step_back_by(1), 1);
        assert_eq!(state.cursor(), 3);
        assert_eq!(state.step_forward_by(1), 1);
        assert_eq!(state.cursor(), 0);
        assert_eq!(state.step_forward_by(4), 4);
        assert_eq!(state.cursor(), 0);
        assert_eq!(state.step_back_by(6), 6);
        assert_eq!(state.cursor(), 2);
    }

    #[test]
    fn set_total_and_base_rate_are_sanitized() {
        let mut state = ReplayState::with_speed(10, PlaybackSpeed::Half, f64::NAN);
        assert_close(state.base_bars_per_second(), DEFAULT_BASE_BARS_PER_SECOND);
        assert_close(state.effective_bars_per_second(), 1.0);
        assert_close(
            state.set_base_bars_per_second(0.0),
            MIN_BASE_BARS_PER_SECOND,
        );
        assert_close(
            state.set_base_bars_per_second(1_000.0),
            MAX_BASE_BARS_PER_SECOND,
        );
        assert_close(
            state.set_base_bars_per_second(f64::INFINITY),
            DEFAULT_BASE_BARS_PER_SECOND,
        );
        state.seek(8);
        state.set_total(5);
        assert_eq!(state.cursor(), 5);
        state.set_total(0);
        assert!(state.is_empty());
        assert!(state.is_paused());
        state.set_total(20);
        assert_eq!(state.total(), 20);
        assert_eq!(state.cursor(), 0);
    }

    #[test]
    fn snapshot_and_labels_reflect_state() {
        let mut state = ReplayState::new(8);
        state.seek(2);
        state.set_speed(PlaybackSpeed::Quadruple);
        assert!(state.play());
        let snapshot = state.snapshot();
        assert_eq!(snapshot.total, 8);
        assert_eq!(snapshot.cursor, 2);
        assert!(snapshot.playing);
        assert_eq!(snapshot.speed, PlaybackSpeed::Quadruple);
        assert_eq!(snapshot.direction, PlayDirection::Forward);
        assert!(!snapshot.looping);
        assert_close(snapshot.progress, 0.25);
        assert_eq!(state.status_label(), "Playing");
        assert_eq!(format!("{}", state.speed()), "4x");
        assert_eq!(format!("{}", state.direction()), "Forward");
        state.stop();
        assert_eq!(state.cursor(), 0);
        assert!(state.is_paused());
        assert_eq!(state.status_label(), "Paused");
    }
}
