# GUI Model Wiring — Step 3

Status as of 2026-12-19: Step 3 is being built. `crates/gui` is a
state/model shell — there is **no window, no chart on screen, and no
interactive control** in this step. The egui/eframe window is Step 7 in
`docs/ROADMAP.md`. Until GitHub Actions CI is green on the exact commit
that contains this document and the modules it describes, everything
below is **unverified**: written is not working.

This document describes how the Step 3 candle/signal state is modelled
so that a later renderer (egui for the Rust variant, pirbaba-gui for
the Pirbaba variant) can draw it without duplicating trading logic. It
makes no profit or accuracy claim, and no state described here is
evidence that the strategy works.

## Owner gate this model serves

- **Symbol / timeframe:** `BTCUSDT`, 15m candles.
- **First strategy:** moving-average crossover, fast SMA 9 / slow SMA 21
  over close prices (see `docs/STEP3.md` for the exact cross rules).
- **Venue:** Binance Spot **testnet only** (`testnet.binance.vision`).
- **No API keys, no orders, live refused.** Nothing in the GUI model
  holds a credential, signs a request, or places, simulates placing,
  or prepares to place an order — on the testnet or anywhere else.
  A signal marker on a chart is a statement about two averages, not a
  position and not an instruction to trade.
- **CI is offline.** CI must not depend on live network. The committed
  fixture (`parity/btcusdt_15m_fixture.json`, 120 candles) is
  **synthetic testnet-shaped data**, labelled as such, because a live
  fetch from the build VM returned HTTP 451. Any candle, marker, or
  number the model shows from that fixture describes invented prices.

## What exists today, honestly

`crates/gui` (package `tbe-gui`, depends only on `tbe-core`, zero
external crates — no egui dependency yet) contains:

- `src/lib.rs` — `Screen` (`Dashboard`, `Chart`, `Positions`, `Risk`,
  `Backtest`) and `AppState { screen, kill_switch }`, plus the Step 2
  foundation modules it wires: `gui_alerts`, `gui_chart_model`,
  `gui_layout`, `gui_order_form`, `gui_pnl_format`,
  `gui_positions_model`, `gui_risk_panel`, `gui_settings`,
  `gui_theme`, `gui_watchlist`, `prop_state`.
- `src/main.rs` — the `trading-bot-gui` binary. It constructs
  `AppState::new()` and prints the starting screen. That is the whole
  program; running it opens nothing.
- Step 3 model modules present on disk in this wave —
  `gui_candle_series`, `gui_ma_lines`, `gui_signal_markers`,
  `gui_replay_state`, `gui_chart_scale`, `gui_candle_tooltip`,
  `gui_fixture_banner`, `gui_live_banner`, `gui_fetch_status`,
  `gui_backtest_panel`, `gui_risk_badge`, `prop_chart`. At the time of
  writing these are **not yet declared in `lib.rs`**; the coordinator
  wires them in, and they count as delivered behaviour only once CI
  passes on the tree that includes that wiring. This document
  describes the intended wiring, not a verified result.

Every model module follows the same contract: pure logic over values
supplied by the caller, no network or file I/O, no credentials, no
endpoint addresses, timestamps passed in rather than read from a
clock, and malformed input (empty series, non-finite or non-positive
prices, duplicate or out-of-order timestamps, flat series) rejected,
filtered, or normalised — never a panic, never a division by zero,
never a silently invented price.

## The Step 3 state pipeline

Data flows one way, from candles to render-ready state. The model
never fetches, never trades, and never reaches back into the CLI:

```text
fixture JSON / testnet fetch result (owned by crates/cli, validated there)
        │  plain OHLCV candles, BTCUSDT 15m
        ▼
gui_candle_series     ordered points, price range, last close,
                      up/down/flat direction, normalised coordinates
        │
        ├──► gui_ma_lines        fast (9) and slow (21) SMA series,
        │                        one point per candle index; warm-up
        │                        and bad-window points are None (gaps
        │                        the renderer skips, never zeroes)
        │
        ├──► gui_signal_markers  crossover events (bar index, side,
        │                        price) as buy/sell markers; can also
        │                        detect crosses from the two MA series
        │
        ├──► gui_chart_model /   bounds, scaling, axis ticks,
        │    gui_chart_scale     screen coordinates for any backend
        │
        └──► gui_candle_tooltip  per-candle hover text model

gui_replay_state      cursor over the same series: how many bars are
                      revealed (0..=total), playing flag, speed
                      multiplier, step forward/back — the GUI feeds
                      it a bar count and elapsed time, it reveals bars

gui_fixture_banner    where the candles came from: synthetic /
                      recorded / unknown — never describable as live
gui_live_banner       live-disabled / live-refused / orders-disabled
                      banner state, severity, dismissibility
gui_fetch_status      fetch lifecycle reported into the model by the
                      layer that actually fetches: idle / fetching /
                      ok / error, counts, bounded history
gui_backtest_panel    label/value rows (with semantic tone) formatting
                      a backtest summary computed elsewhere
gui_risk_badge /      risk and kill-switch presentation state
gui_risk_panel
gui_alerts            operator alert list with severity + ack state
```

Wiring rules that keep this honest:

1. **One source of candles.** The chart, MA lines, markers, tooltip,
   and replay cursor all index the same validated candle series by
   bar index. A marker's bar index must point at the candle whose
   close produced the cross; the MA point at index *i* aligns with
   candle *i*. If the series is replaced (new fixture, new fetch),
   every derived series is rebuilt from it — no stale markers over
   new candles.
2. **Warm-up is a gap, not a value.** No signal exists until the slow
   average does (the first 20 bars at 9/21). `gui_ma_lines` carries
   `None` there and `gui_signal_markers` emits nothing there. A
   renderer must draw a gap; plotting zero would invent a price.
3. **Replay reveals, it does not recompute.** `gui_replay_state` only
   controls how many bars are visible. Crosses and MA values are
   computed over closed bars exactly as the CLI replay computes them
   (no look-ahead: a cross on closed bar *t* is known at bar *t*, and
   the backtest fills at bar *t+1* open — see `docs/STEP3.md`).
   Scrubbing the cursor backwards must not change any marker; it only
   hides bars after the cursor.
4. **Provenance is always on screen.** Whenever candles come from the
   fixture, `gui_fixture_banner` labels them synthetic (or recorded /
   unknown) and `gui_live_banner` states that live trading is
   disabled and no orders are placed. A live environment, an explicit
   live request, or an orders-enabled flag is a critical,
   non-dismissible banner — the model refuses to present that state
   as normal. `gui_fetch_status` likewise normalises any source label
   claiming "live" back to testnet. These banners are part of the
   state, not decoration a renderer may drop.
5. **Numbers are formatted, not improved.** `gui_backtest_panel` and
   `gui_pnl_format` only format values computed by the backtest/CLI
   layer, fees and drawdown included; non-finite inputs render as
   `n/a`. A fixture backtest shown through this panel describes
   invented prices and proves only that the arithmetic behaves.
6. **No order path.** `gui_order_form` and `gui_positions_model` are
   Step 2 presentation models. In Step 3 they must not become a route
   to placing anything: there are no keys to sign with, no signed
   request code, and no venue call in this crate. If a future step
   adds paper trading, it lands behind its own owner gate and risk
   checks first (see `docs/ROADMAP.md`), not by enabling a form.

## egui later (Step 7), pirbaba-gui target

- **Rust variant:** the real window is Step 7 — egui/eframe over the
  same core engine as the CLI, drawing exactly this model state
  (chart + indicators, positions, P&L, risk panel, strategy controls,
  backtest results). No duplicated trading logic in the GUI crate:
  the renderer maps model state (points, gaps, markers, banner
  severity/text, panel rows, tones) to pixels and forwards user
  intent (screen change, replay play/pause/step, alert acknowledge)
  back into the model. Adding egui means adding the workspace's first
  external GUI dependency; that decision, and its CI cost on Ubuntu,
  Windows, and macOS, belongs to the Step 7 gate, not this step. The
  owner's own run of the window is the final verdict on look and
  behaviour — green CI does not replace it.
- **Pirbaba variant:** Pirbaba has no GUI library today, so the
  Banglish variant stays CLI-only and GUI parity is impossible in
  Step 3. Per the owner ruling recorded in `docs/PIRBABA_PROBLEMS.md`
  (P4), the fix is a full GUI library in its own public repo,
  `turjaun985123/pirbaba-gui` — no GUI library code is built in this
  repository. The bot dashboard over this same candle/signal model is
  that library's acceptance app; the Pirbaba GUI lands when the
  library exists, on the owner's start gate, and not before. Until
  then, parity between the variants is signal-output parity over the
  fixture (`parity/expected.txt`), not screen parity.

Keeping the model renderer-agnostic is what makes both targets
possible: egui and pirbaba-gui consume the same state shapes, so a
marker, a warm-up gap, or a fixture banner means the same thing in
both variants.

## What this model deliberately does not do

- No window, rendering, input handling, or theming beyond the
  `gui_theme` / `gui_layout` presentation models.
- No fetching, streaming, or WebSocket feed; `gui_fetch_status` only
  records status another layer reports. Fetch stays the CLI's
  one-shot testnet REST call (see `docs/STEP3.md`).
- No persistence: no SQLite, no candle store in this crate. The
  Step 3 store that actually runs is the CLI's CSV store and audit
  log.
- No paper trading, no positions from real fills, no P&L from a live
  account. Position/P&L models format supplied values only.
- No other symbols, timeframes, or strategies as supported surface.
  Defaults are BTCUSDT / 15m / 9 / 21 throughout the Step 3 modules;
  other values are model parameters, not a gated configuration.

## Gate for this wiring

The Step 3 GUI model counts as delivered only when, on the same
commit as the rest of Step 3:

1. The coordinator has wired the Step 3 modules into
   `crates/gui/src/lib.rs` and GitHub Actions CI is green on Ubuntu,
   Windows, and macOS (`cargo fmt --all --check`, clippy with
   `-D warnings`, `cargo test --workspace`, `cargo build
   --workspace`). CI is the only judge; no local build, test, or lint
   run counts as proof, and CI runs offline against the synthetic
   fixture.
2. Model tests cover the honesty edges: warm-up gaps are `None`, not
   zero; no marker before the slow average exists; empty/flat/
   non-finite series do not panic; the fixture banner never describes
   synthetic data as live; a live/orders-enabled state produces the
   critical non-dismissible banner; replay cursor clamps to
   `0..=total`.
3. The safety rules are intact in the merged tree: testnet only, no
   API key material anywhere in code, config, tests, fixtures, or
   docs, no order-placement code path, `live` refused by the CLI.

If any of these fail, the GUI model is written, not working, whatever
else landed. See `docs/STEP3.md` for the full Step 3 scope and gates,
`docs/ROADMAP.md` for the Step 7 GUI gate, and
`docs/PIRBABA_PROBLEMS.md` P4 for the pirbaba-gui target.
