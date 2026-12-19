# Parity slice — Step 5 RSI + ATR-regime integer summary (Rust vs Pirbaba)

Status as of 2026-12-19: this document defines the Step 5 parity slice
exactly as implemented in the tree. Until GitHub Actions CI is green
on the exact commit containing this document, both implementations,
and `parity/expected.txt`, parity is **unverified** — written is not
working. The CI verdict for that commit is measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md.
Nothing here is a profit or accuracy claim; the slice proves only
that two implementations of the same integer arithmetic agree on one
bounded input. The Step 5 walk-forward results themselves (OOS
compounded return per strategy family, against the pass gate of
positive-after-costs) are measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md and live in
`docs/RESULTS_STEP5.md`, not here.

## Purpose and place in Step 5

Trading Bot Expert is built twice from one spec: a Rust variant
(CLI + GUI) and a Pirbaba variant written in Banglish, to dogfood
the Pirbaba language on a real project. The parity contract is the
same as Steps 3–4 (`docs/PARITY_STEP3.md`, `docs/WF_PARITY.md`):
same input, same algorithm, **byte-identical stdout**, diffed in CI
against the committed `parity/expected.txt`.

Step 5 compares, by walk-forward over the recorded BTCUSDT 15m
dataset extended to 12 months (2025-12-01..2026-11-30, 35,040
candles, Binance public archive, checksum-verified; train 30d /
test 7d / step 7d, 47 folds, parameters selected on train only,
long-only, closed-bar signal, next-open fill, fees 10 bps +
slippage 5 bps per side by default, sensitivity 0/5/10/15/20):

- (a) MA crossover grid, fast [5, 9, 12, 21] × slow [21, 30, 50, 100],
  fast < slow — 15 pairs;
- (b) RSI mean-reversion, Wilder RSI period [7, 14], buy cross
  below [25, 30, 35], exit RSI >= [50, 60] or stop-loss 300 bps or
  max-hold 96 bars — 12 combos;
- (c) RSI + regime filter, the same 12 × regime [EMA200 slope up
  over 96 bars, ADX14 < 25 ranging, ATR14/close <= 0.004 volatility
  gate] — 36 combos;
- (d) buy-and-hold benchmark per fold.

The Pirbaba parity slice does **not** reproduce that walk-forward.
It is one fixed-configuration fingerprint of family (c)'s shape —
RSI mean-reversion behind the ATR volatility gate — over a bounded
tail of the recorded data, in integer arithmetic both languages
reproduce exactly. Grid selection, fold handling, the EMA200-slope
and ADX regimes, the cost-sensitivity sweep, and compounded OOS
returns are Rust-side in Step 5. Claiming Pirbaba walk-forward
parity today would be false, for the same data-loading reason as
Step 4: the full dataset is 35,040 candles, and the Pirbaba variant
still cannot read it itself (see "P7/P8 workarounds" below).

Execution stays Binance Spot **testnet only**; the slice touches no
network, needs **no API keys**, and places **no orders**. The
recorded archive data is for backtesting only and is never an
execution venue. Live endpoints are refused until the owner orders
otherwise in a named step.

## The slice, precisely

### Input

- The **last 120 recorded candles** of
  `data/btcusdt_15m_recorded.csv` — the final 30 hours of the
  12-month recorded window. "Last N" is re-derivable from the CSV
  without a magic offset, and 120 is the size the P7/P8 workarounds
  below are proven at.
- Opens, highs, lows, and closes all enter this slice (RSI needs
  closes; ATR needs high/low/previous close; fills need opens).
  Volume and timestamps do not, and are not embedded.
- **Known asymmetry, recorded not hidden:** the Rust parity binary
  (`crates/cli/src/bin/parity.rs`, `print_rsi_regime`) reads the
  last 120 rows from the committed CSV; the Pirbaba variant
  (`pirbaba/main.prr`) embeds the same 120 candles as integer-cent
  array literals, because CI installs the released Pirbaba v0.9.0
  binary, whose std has no JSON/CSV parser (problem P2 in
  `docs/PIRBABA_PROBLEMS.md`; the JSON/HTTP fix landed in
  pirbaba-lang main but is not in a release CI installs, so the
  variant does not depend on unreleased std). Parity therefore
  proves the arithmetic matches, **not** that Pirbaba can load the
  dataset. If the CSV is regenerated, the embedded arrays must be
  regenerated from its new tail in the same commit, or CI goes
  red — which is the point.

### Fixed configuration (and how it relates to the grid)

- Wilder RSI, period **14**; buy when RSI crosses **below 30.00**
  (previous bar >= 30.00, current bar < 30.00).
- Regime gate: **ATR14 / close <= 0.004** (40 bps), evaluated on
  the signal bar. This is family (c)'s volatility-gate regime,
  the only one of the three regimes in the parity slice.
- Exit on the first of: RSI >= **55.00**, stop-loss (close <=
  entry × 9700/10000, i.e. 300 bps below the cost-loaded entry),
  or max-hold **96 bars** from the fill bar.
- Long-only, at most one position, no re-entry on the exit bar.
  Signal on a closed bar, fill at the **next bar's open** — no
  look-ahead. Entry and exit both require a next bar inside the
  slice; a position still open at the end is force-closed at the
  final bar's close so every entry has a matching exit in the
  count.
- Costs: 15 bps per side (10 fee + 5 slippage, the Step 5
  default), applied as entry `open * 10015 / 10000` and exit
  `open * 9985 / 10000`, truncating. This is the only cost point
  the slice checks; the 0/5/10/15/20 sensitivity sweep is
  Rust-side.

Honest mismatch, stated plainly: period 14, buy-below 30, the
300 bps stop, the 96-bar max-hold, and the ATR gate are all grid
values, but the exit threshold **55.00 is not** — the grid exits
at RSI >= 50 or >= 60. The slice is therefore a fingerprint of
the RSI+ATR arithmetic shape, not a reproduction of any single
grid cell, and it must never be quoted as evidence about a grid
combo's walk-forward result. Pinning the slice to an exact grid
cell (exit 50 or 60) is a deliberate future vector change, done
in both implementations and this document in one commit, not a
silent edit.

### Arithmetic (integer-only, by design)

Float formatting is the classic way two languages disagree on
identical math, so the slice uses integers end to end, extending
the Step 3/4 rules:

1. Prices are **integer cents** (whole part × 100 plus the first
   two fractional digits, zero-padded; further digits truncated,
   not rounded — the recorded CSV carries two decimals, so
   truncation never bites on this slice).
2. RSI seeding: average gain and average loss over the first 14
   close-to-close diffs (bars 1..=14), each scaled ×1000:
   `avg = sum(max(diff, 0)) * 1000 / 14` (and symmetrically for
   losses), truncating integer division. No data before the
   slice seeds the averages — the slice is self-contained, and
   both variants must treat it that way even though the Rust
   side could see earlier CSV rows. This differs from the
   Rust walk-forward, which warms indicators on train-window
   history; the slice's RSI is a slice-local quantity.
3. Wilder smoothing from bar 15 on:
   `avg_gain = (avg_gain * 13 + max(diff, 0) * 1000) / 14`, and
   likewise for losses, truncating at every step. The ×1000
   scale keeps three extra digits without leaving integer math;
   it is a pinned convention, not an approximation either side
   may "improve" alone.
4. RSI reported ×100:
   `RSI_X100 = 10000 - 10000 * avg_loss / (avg_gain + avg_loss)`,
   truncating. If `avg_loss == 0`, RSI is defined as 10000
   (100.00) — including the degenerate flat-series case where
   both averages are 0. That quirk is pinned here so neither
   side special-cases it differently.
5. ATR seeding and smoothing mirror RSI: true range
   `max(high - low, |high - prev_close|, |low - prev_close|)`
   in cents, seeded as the mean of bars 1..=14 scaled ×1000,
   then Wilder-smoothed `(atr * 13 + true_range * 1000) / 14`
   from bar 15 on, truncating.
6. ATR in bps of close: `atr_bps = atr * 10 / close_cents`
   (the ×1000 ATR scale and the ×10000 bps scale reduce to ×10),
   truncating. The regime gate is `atr_bps <= 40`, the integer
   form of ATR/close <= 0.004. Note the truncation: a true ratio
   marginally above 0.004 can truncate to 40 and pass the gate.
   Both sides truncate identically, so parity holds; the
   Rust walk-forward's float gate may classify such a borderline
   bar differently, which is one more reason the slice is a
   fingerprint, not a grid-cell reproduction.
7. Per-trade return is integer bps,
   `(exit - entry) * 10000 / entry`, sign handled explicitly so
   truncation is toward zero on gains and losses alike, and the
   reported figure is the **sum** of per-trade bps
   (`RSI_REGIME_SUM_BPS`). A sum is not a compounded return and
   must never be quoted as one; compounding needs a pinned
   fixed-point rule (scale, truncation, order) before it can be
   a parity quantity.
8. Final signal: `LONG` if a position is still open at the slice
   end (before the force-close that completes its trade count),
   else `FLAT`. There is no `SHORT` — the strategy is long-only.
   The label describes the slice simulation only; no position
   is opened from it.

### Expected output (appended after the Step 3/4 blocks)

These six lines sit between the `REC_*` block and `RISK=OK` in
`parity/expected.txt`, and both variants must produce the whole
file byte-identically (LF endings, trailing newline, stdout only
diffed):

```text
RSI_REGIME_CANDLES=120
RSI_LAST_X100=6411
ATR_BPS_LAST=48
RSI_REGIME_TRADES=1
RSI_REGIME_SUM_BPS=-100
RSI_REGIME_SIGNAL=FLAT
```

Field by field: 120 candles consumed; final-bar RSI 64.11;
final-bar ATR 48 bps of close (above the 40 bps gate, so no new
entry could trigger on the final bar regardless of RSI); 1
completed long trade in the slice; summed trade return −100 bps
after 15 bps/side costs; flat at the end. Read honestly: one
trade over the final 30 recorded hours, negative after costs.
That is a fingerprint of the arithmetic on real recorded prices,
not a performance claim — and as a performance number it is
negative anyway. It says nothing about whether family (c) passes
the Step 5 gate; that verdict is measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md from
the 47-fold walk-forward, reported negative if negative.

## P7/P8 workarounds (why the slice looks the way it does)

Two Pirbaba v0.9.0 problems shape this slice; both are logged
with repros in `docs/PIRBABA_PROBLEMS.md`, and this repo never
patches the Pirbaba compiler — fixes belong to the Pirbaba
creator chat.

**P7 — large array literal traps at runtime.** A single
`[songkhya; 120]` literal indexed in bounds failed with
"array index out of bounds" in Step 3 CI (run 50510088117).
Workaround, unchanged since Step 3: **never exceed 60 elements
per array literal**. The Step 5 slice needs four series × 120
values, embedded as eight `[songkhya; 60]` arrays
(`rec_open_0/1`, `rec_high_0/1`, `rec_low_0/1`,
`rec_close_0/1`) alongside the Step 3 fixture's two close arrays
— ten 60-element literals in `pirbaba/main.prr` in total. 60 is
proven; 120 is proven broken; the exact threshold between them
is unknown until the creator chat bisects it. High/low arrays
are new in Step 5 (ATR needs them); opens/closes were already
embedded for the Step 4 recorded slice, whose tail this slice
shares.

**P8 — many-parameter accessor / large embedded dataset type
mismatch.** Step 4's attempt to scale to 480 recorded candles
with 8-array accessor functions (9–10 parameters) failed in CI
(run 50513500859) with an unlocated `type mismatch` past end of
file. Workaround, and the reason the Step 5 slice stays at 120
candles despite the dataset growing to 35,040: **no
many-parameter accessor is introduced**. The single proven
two-array accessor `close_at(a, b, i)` (dispatch `i < 60` →
`a[i]`, else `b[i - 60]`) is reused for every series — despite
its name it is series-agnostic — and all RSI/ATR logic is
inlined in `mul()` over locals, with no new helper functions
taking array parameters. The cost is real and stated: `mul()`
grows, locals multiply, and the next slice extension risks
hitting P8's unknown threshold (parameter count vs locals vs
file size is unbisected) with an error that names no location.
If that happens, it is logged as a new problem (P9) with repro
and recommended agent count; the response is to shrink the
slice or wait for the fix, never to edit `expected.txt` to make
CI green.

What unblocks more than this slice is unchanged from Step 4: a
released Pirbaba std with JSON/CSV parsing (P2) so the variant
reads `data/btcusdt_15m_recorded.csv` itself, or a hand-rolled
narrow CSV parser in bot code over std file IO with its own
parse-proof parity lines. P7's fix alone does not unblock
walk-forward parity — embedding 35,040 candles as literals
would be a data dump, not a vector, even if it stopped
trapping. Until a data path lands in a release CI installs,
this 120-candle slice is the whole Pirbaba Step 5 claim, and
reports must say so.

## How CI enforces it

The `pirbaba-parity` job in `.github/workflows/ci.yml` (Ubuntu)
is the only judge; no local run counts as proof. It installs
the released Pirbaba binary via the pirbaba-lang `install.sh`
(with the P6 std-copy workaround), runs the Rust parity binary
against the fixture and recorded CSV, runs
`pirbaba chalao pirbaba/main.prr`, and diffs each stdout
against `parity/expected.txt`. Either diff non-empty fails the
job. The job needs no API keys and cannot place an order; its
only network use is installing the Pirbaba release.

## Changing the vector

`parity/expected.txt` is a contract, not a snapshot to refresh
reflexively. It changes only when the vector deliberately
changes: dataset regenerated (regenerate the embedded tail
arrays and the `REC_*`/`RSI_REGIME_*` lines in the same commit,
manifest updated), configuration pinned to a grid cell, or
arithmetic rule changed (both implementations and this document
in the same commit; the expected file follows from the new
definition, never the other way round). A diff failure with no
intended change is a bug in whichever variant moved — fix that
side. If the divergence is a Pirbaba compiler/stdlib problem,
log it in `docs/PIRBABA_PROBLEMS.md` with a minimal repro for
the creator chat.

## What Step 5 parity does and does not prove

Proves, when the `pirbaba-parity` CI job is green on the exact
commit:

- Both variants implement the same Wilder RSI(14) and ATR(14)
  integer arithmetic — seeding, ×1000 scaling, smoothing,
  truncation, the zero-loss RSI definition, and the bps gate —
  on real recorded prices.
- The Pirbaba variant's long-only RSI+ATR-regime trade
  simulation (cross-below entry, next-open fills, 15 bps/side
  integer costs, RSI/stop/max-hold exits, force-close at slice
  end) matches Rust trade-for-trade on the 120-candle tail.
- The P7 workaround (60-element chunks) extends to four series
  and the P8 workaround (one two-array accessor, inlined logic)
  holds at this size without trapping.

Does not prove:

- Walk-forward parity: the 15/12/36-combo grids, 47-fold
  train-only selection, OOS metrics, buy-and-hold comparison,
  and the cost-sensitivity sweep are Rust-only in Step 5.
- The EMA200-slope and ADX14 regimes: only the ATR volatility
  gate is in the slice. RSI period 7 and the other buy/exit
  thresholds are likewise unexercised by parity.
- That any strategy passes the Step 5 gate (OOS compounded
  return positive after costs), or anything about profitability
  or accuracy. The slice's own sum is −100 bps; the
  walk-forward verdict is measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md and is
  reported negative if it is negative.
- That Pirbaba can load the recorded dataset: the slice is
  embedded literals (P2), kept in sync with the CSV tail by
  hand and by CI diff, at a size capped by P7/P8.
- Risk gating of simulated or real trades: `RISK=OK` remains
  the Step 3 fixed-input check, and no orders exist to gate.

## Safety restated

Recorded archive data for backtesting only; execution
testnet-only (`testnet.binance.vision`), public data only, no
API keys or signed requests in either variant, no order
placement live or testnet, `live` refused by the CLI. A parity
slice that needed a key, a live endpoint, or an order would be
a different project than the one the owner gated, and it does
not start without his explicit order in a named step.

See `docs/PARITY_STEP3.md` and `docs/WF_PARITY.md` for the
vectors this extends, `docs/STEP5.md` for the step overview and
gates, `docs/RESULTS_STEP5.md` for the measured walk-forward
verdict, and `docs/PIRBABA_PROBLEMS.md` for P2 (JSON), P7
(array literal trap), and P8 (many-parameter accessor), the
three problems that shape everything above.
