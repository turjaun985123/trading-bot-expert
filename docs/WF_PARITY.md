# Walk-forward parity — Pirbaba slice design and the P7 workaround

Status as of 2026-12-19 (Step 4): this document defines how the Pirbaba
(Banglish) variant participates in Step 4, and — just as importantly —
where it does **not**. Until GitHub Actions CI is green on the exact
commit containing this document, both implementations, and
`parity/expected.txt`, parity is **unverified**: written is not working.
Nothing here is a profit or accuracy claim. The measured walk-forward
result so far is negative (see "Honest context" below), and parity
proves only that two implementations of the same arithmetic agree.

## The Step 4 shape, in one paragraph

Step 4 adds recorded-data backtest depth plus walk-forward validation
on real recorded BTCUSDT 15m data: 8,736 candles, Sep–Nov 2026, from
the `data.binance.vision` public archive, committed as
`data/btcusdt_15m_recorded.csv` (provenance and checksums in
`data/MANIFEST.md`). Walk-forward: train 30d / test 7d / step 7d,
MA fast/slow grid fast ∈ {5, 9, 12, 21}, slow ∈ {21, 30, 50, 100},
fast < slow, parameters selected on the train window only, metrics
reported out-of-sample (OOS). Costs default to fees 10 bps + slippage
5 bps per side, with a sensitivity sweep over total cost per side of
0/5/10/15/20 bps. No look-ahead: signals form on a closed bar and
fill at the next bar's open. Long-only. Execution remains Binance
Spot **testnet only**, no API keys, no orders, live refused; the
recorded archive data is for backtesting only and is never an
execution venue.

## The parity problem Step 4 creates

The Step 3 parity vector (`docs/PARITY_STEP3.md`) works because the
input is tiny: 120 synthetic closes, embedded in the Pirbaba variant
as integer-cent array literals because Pirbaba std has no JSON parser
(problem P2 in `docs/PIRBABA_PROBLEMS.md`), and split into two
60-element arrays because a single 120-element array literal trapped
at runtime with "array index out of bounds" on Pirbaba v0.9.0
(problem P7, hit in CI run 50510088117).

Step 4's real input is 8,736 recorded candles with opens **and**
closes. Embedding that the Step 3 way collides with P7 head-on:

- At the proven-safe chunk size of 60, one series needs
  ⌈8736 / 60⌉ = 146 arrays; opens plus closes need 292 arrays.
- Every accessor (`open_at`, `close_at`) becomes a 146-branch
  if-chain, and every SMA call must thread 146 array references
  through its signature — Pirbaba has no slice-of-arrays or heap
  vector type in the variant's current vocabulary to hide this.
- The source file becomes mostly data literals: unreviewable, and a
  single transcription error is indistinguishable from a compiler
  bug until CI diffs it.

That is not a parity vector; it is a data dump with a program
attached. So Step 4 splits parity into two tiers, honestly labelled:

1. **Recorded slice parity (implemented now):** the Pirbaba variant
   replays a bounded slice of the recorded data with the same
   integer arithmetic as Rust, byte-identical stdout diffed in CI.
   This proves the Pirbaba variant's signal/trade arithmetic on real
   recorded prices, including next-open fills and per-side costs.
2. **Full walk-forward parity (designed here, not implemented):**
   fold-by-fold grid selection and OOS metrics in Pirbaba. This
   waits on a data-loading path that does not require embedding
   8,736 candles as literals (see "What unblocks full WF parity").

The full walk-forward itself runs in the Rust variant in Step 4.
Claiming Pirbaba walk-forward parity today would be false, and this
document exists partly to keep that claim from being made by
accident.

## Tier 1: the recorded slice, precisely

### Slice selection

- The **last 480 candles** of `data/btcusdt_15m_recorded.csv`
  (data rows 8256–8735, the final 5 days of the recorded window).
  The tail is chosen deliberately: it is the most recent recorded
  regime, it overlaps the final walk-forward test window, and "last
  N" is a rule anyone can re-derive from the CSV without a magic
  offset.
- 480 = 8 chunks × 60, the P7-safe chunk size proven in Step 3.
  Opens and closes are embedded as integer cents in
  `rec_open_0..7` / `rec_close_0..7`, each `[songkhya; 60]`, in
  `pirbaba/main.prr`. High, low, volume, and timestamps do not enter
  the slice arithmetic and are not embedded.
- The Rust parity binary reads the same last-480 slice from the
  committed CSV; the Pirbaba variant embeds it. That asymmetry is
  the same known one as Step 3 (P2: no JSON/CSV parsing in std yet),
  recorded rather than hidden: parity proves the arithmetic matches,
  not that Pirbaba can load the dataset itself. If the CSV is ever
  regenerated, the embedded arrays must be regenerated from its new
  tail in the same commit, or CI goes red — which is the point.

### Accessors (the P7 workaround, generalised)

`rec_open_at` / `rec_close_at` take all eight chunk arrays plus an
index and dispatch by range (`i < 60` → chunk 0 at `i`, `i < 120` →
chunk 1 at `i - 60`, …), returning 0 out of range. `rec_sma_x100`
sums closes through the accessor, exactly as Step 3's
`sma_cents_x100` did over two chunks. Rules for anyone extending
this:

- **Never exceed 60 elements per array literal** until P7 is fixed
  and the fix is in the released binary CI installs. 60 is proven;
  120 is proven broken; the exact threshold between them is unknown
  (bisecting it is the Pirbaba creator chat's triage step, per P7's
  20-agent recommendation — this repo never patches the compiler).
- Chunk count is the scaling knob, and it scales badly: signatures
  grow by one parameter per chunk per series. 8 chunks is
  manageable; 146 is not. Treat ~8–16 chunks as the practical ceiling
  for embedded-literal parity and solve data loading instead of
  pushing past it.
- Accessors return 0 out of range rather than trapping, so a logic
  bug produces a wrong-but-visible number in the CI diff instead of
  a crash with no output. Callers must still bounds-check their
  indices (the slice loop does: fills require `ri + 1 < 480`).

### Arithmetic (integer-only, same rules as Step 3)

1. Prices are integer cents; SMA at bar `end`, period `p`, is
   `sum(close_cents[end-p+1 ..= end]) * 100 / p`, truncating integer
   division, reported as cents×100.
2. Fixed MA 9/21 for the slice (the owner's gated Step 3
   configuration). The slice deliberately does **not** do grid
   selection: selection is the walk-forward tier's job, and mixing a
   miniature selection into the slice would prove neither thing
   cleanly.
3. Warm-up: evaluation starts at slice bar 20, the first bar with a
   slow SMA. No data before the slice seeds the averages — the slice
   is self-contained, and both variants must treat it that way even
   though the Rust side could see earlier CSV rows.
4. Side/cross rules are Step 3's: side 1 if fast > slow, 2 if
   fast < slow, 0 if equal; a cross is a change between consecutive
   non-zero sides; equal bars neither count nor reset.
5. Long-only trade simulation on crosses, no look-ahead: a cross to
   side 1 at closed bar `ri` enters at bar `ri + 1`'s **open**; a
   cross to side 2 exits at the next bar's open. A position still
   open at the slice end is force-closed at the final bar's close
   (bar 479) so every entry has a matching exit in the count.
6. Costs: 15 bps per side (10 fee + 5 slippage, the Step 4 default),
   applied in integer arithmetic as entry `open * 10015 / 10000`
   and exit `open * 9985 / 10000`, truncating. This is the only cost
   point the slice checks; the 0/5/10/15/20 bps sensitivity sweep is
   Rust-side in Step 4.
7. Per-trade return is integer bps,
   `(exit - entry) * 10000 / entry`, sign handled explicitly so
   truncation is toward zero on both gains and losses, and the
   reported figure is the **sum** of per-trade bps
   (`REC_SUM_TRADE_BPS`). A sum is not a compounded return and must
   never be quoted as one; compounding in integer arithmetic needs
   a pinned scaling rule (see Tier 2) before it can be a parity
   quantity.

### Expected output (appended to the Step 3 lines)

```text
RECORDED_CANDLES=480
REC_SIGNAL=LONG
REC_SMA_FAST_CENTS_X100=593364477
REC_SMA_SLOW_CENTS_X100=587603214
REC_CROSSES=26
REC_TRADES=13
REC_SUM_TRADE_BPS=-335
```

These lines sit between the Step 3 block and `RISK=OK` in
`parity/expected.txt`, and both variants must produce the whole file
byte-identically. Read them honestly: 13 long-only trades over the
last 5 recorded days, summed trade return −335 bps after 15 bps/side
costs. That is a fingerprint of the arithmetic on real prices, not a
performance claim — and as a performance number it is negative
anyway. `REC_SIGNAL=LONG` describes the final bar's averages only;
no position is opened from it.

## Tier 2: full walk-forward parity — design, not yet built

When data loading is solved (below), the Pirbaba variant should
reproduce the Rust walk-forward fold by fold, as an additional
parity block. The design pins, in advance, everything that could
otherwise drift between implementations:

- **Folds:** train 30d (2,880 bars) / test 7d (672 bars) / step 7d
  over the 8,736 recorded bars → 8 folds. Fold boundaries are bar
  indices, stated in the output, not dates, so no timezone or
  calendar logic enters parity.
- **Grid:** fast ∈ {5, 9, 12, 21}, slow ∈ {21, 30, 50, 100},
  fast < slow → 13 legal pairs (21/21 excluded). Every pair is
  evaluated on the train window only; the test window is touched
  once, with the selected pair.
- **Selection metric and tie-break must be pinned before
  implementation** — this is an open design decision, not a detail:
  the metric (e.g. train summed trade bps at 15 bps/side, matching
  Tier 1's integer quantity) and a deterministic tie-break (e.g.
  smallest fast, then smallest slow) must be written here and
  implemented identically in Rust first. A parity vector whose
  selection rule is "whatever each side does" proves nothing.
- **Warm-up across the fold boundary:** test-window signals may use
  closes from the end of the train window to seed SMAs (that is
  past data, not look-ahead), but no test bar may influence
  selection, and the first test fill is still next-open after a
  closed-bar signal. Whether positions carry across fold boundaries
  or force-close at each test-window end must also be pinned;
  Tier 1's force-close rule is the default candidate.
- **Output shape:** one line per fold —
  `WF_FOLD=<k> FAST=<f> SLOW=<s> TEST_TRADES=<n> TEST_SUM_BPS=<b>` —
  plus a final `WF_FOLDS=8` line. Summed bps, not compounded, until
  a fixed-point compounding rule (scale, truncation, order) is
  pinned here. The Rust walk-forward may report compounded OOS
  return for humans; the parity block reports the integer quantity
  both languages can reproduce exactly.
- **Sensitivity sweep** (0/5/10/15/20 bps per side) joins parity
  only after the 15 bps fold block is green; each cost point is a
  separate line set, never a float.

### What unblocks Tier 2

Any one of these, in rough order of preference:

1. **P2 fixed** (std JSON) or a std CSV/text-table reader: the
   Pirbaba variant reads `data/btcusdt_15m_recorded.csv` directly,
   like Rust. Embedding disappears entirely. (10 agents after
   triage, per P2.)
2. **Hand-rolled narrow CSV parser in bot code** over std file IO:
   the format is fixed (`open_time_ms,open,high,low,close,volume`,
   two-decimal prices), so a cents-exact parser is feasible without
   waiting for std. This is bot code, not a compiler patch, so it is
   allowed in this repo — but it needs its own parity lines
   (row count, first/last close) proving the parse before any
   walk-forward line is trusted.
3. **P7 fixed plus a heap vector type:** one 8,736-element array
   stops trapping, but embedding 17,472 literals is still a data
   dump. P7's fix alone does not unblock Tier 2; it only raises the
   Tier 1 chunk ceiling. Do not let a P7 fix be mistaken for a data
   path.

Until one lands, Tier 1 is the whole Pirbaba Step 4 claim, and
reports must say so.

## Honest context (measured, not marketed)

The coordinator's Python check of the Step 4 walk-forward design on
the recorded data: 8 folds, OOS compounded return about **−18%** at
15 bps/side, versus buy-and-hold about **−24%** over the same OOS
span. Losing less than buy-and-hold in a falling market, with a
long-only MA-crossover grid selected on train windows, is not an
edge and must not be described as one. These figures are a
pre-implementation check, not CI-verified Rust output; the Rust
walk-forward's own reported numbers, once CI is green on the exact
commit, supersede them. No accuracy, win-rate, or profit claim
follows from anything in this document.

## Changing the vector

Same contract as Step 3: `parity/expected.txt` changes only when the
vector deliberately changes. Regenerating the recorded CSV means
regenerating the embedded tail arrays and the `REC_*` lines in the
same commit, with the manifest updated. A diff failure with no
intended change is a bug in whichever variant moved — fix that side,
never edit the expected file to go green. If the divergence is a
Pirbaba compiler/stdlib problem, log it in
`docs/PIRBABA_PROBLEMS.md` with a minimal repro for the Pirbaba
creator chat (P7's entry is the template); this repo never patches
the Pirbaba compiler.

## What Step 4 parity does and does not prove

Proves, when the `pirbaba-parity` CI job is green on the exact
commit:

- Both variants implement the same SMA/cross arithmetic on real
  recorded prices, not only on the synthetic Step 3 fixture.
- The Pirbaba variant's long-only trade simulation — next-open
  fills, 15 bps/side integer costs, force-close at slice end —
  matches Rust trade-for-trade on the 480-candle tail.
- The P7 workaround (60-element chunks + range-dispatch accessors)
  scales to at least 8 chunks per series without trapping.

Does not prove:

- Walk-forward parity: grid selection, fold handling, OOS metrics,
  and the cost-sensitivity sweep are Rust-only in Step 4 (Tier 2
  above is a design, awaiting a data-loading path).
- That Pirbaba can load the recorded dataset: the slice is embedded
  literals (P2), kept in sync with the CSV tail by hand and by CI
  diff.
- Anything about profitability: the slice sum is −335 bps and the
  walk-forward check is about −18% OOS. Both are negative; parity
  is about agreement, not performance.
- Risk gating of simulated or real trades: `RISK=OK` remains the
  Step 3 fixed-input check, and no orders exist to gate.

## Safety restated

Recorded archive data for backtesting only; execution testnet-only
(`testnet.binance.vision`), public data only, no API keys or signed
requests in either variant, no order placement live or testnet,
`live` refused by the CLI. A parity tier that needed a key, a live
endpoint, or an order would be a different project than the one the
owner gated, and it does not start without his explicit order in a
named step.

See `docs/PARITY_STEP3.md` for the Step 3 vector this extends,
`data/MANIFEST.md` for dataset provenance, and
`docs/PIRBABA_PROBLEMS.md` for P2 (JSON) and P7 (array literal trap),
the two problems that shape everything above.
