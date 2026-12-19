# Step 4 — Recorded-Data Backtest Depth + Walk-Forward

Status as of 2026-12-19: Step 4 is being built. Until GitHub Actions CI
is green on the exact commit that contains this document and the code it
describes, Step 4 is **unverified** — written is not working. The one
measured result quoted below comes from a coordinator-side Python check
over the recorded dataset; it is reported as measured on that data only,
it is negative, and it is not evidence that the strategy works. This
document makes no profit or accuracy claim.

## Owner gate for this step

The owner set the Step 4 target on 2026-12-19: **recorded-data backtest
depth + walk-forward**. Step 3 proved the pipeline end to end on a
synthetic fixture; Step 4 is the first step that measures the strategy
on real recorded market data, with parameters selected out-of-sample
discipline (train-only selection, test-only scoring) instead of a single
in-sample run.

Unchanged from earlier steps:

- **Symbol / timeframe:** `BTCUSDT`, 15m candles.
- **Strategy family:** moving-average crossover, long-only.
- **Execution venue:** Binance Spot **testnet only**
  (`testnet.binance.vision`). The recorded archive data below is for
  measurement only and is never an order path.
- **No API keys, no orders, live refused.** Nothing in Step 4 places,
  simulates placing, or prepares to place an order on any venue,
  testnet included. Paper trading still lands in its own named step.

## Data: real recorded candles

Step 4 replaces the synthetic fixture as the measurement input with
real recorded history:

- **File:** `data/btcusdt_15m_recorded.csv`, columns
  `open_time_ms,open,high,low,close,volume`.
- **Source:** Binance public historical archive (`data.binance.vision`),
  spot monthly klines `BTCUSDT/15m`, September–November 2026.
- **Coverage:** 2026-09-01 00:00 UTC to 2026-11-30 23:45 UTC, 91 days,
  **8,736 candles**, no gaps (900,000 ms spacing verified).
- **Integrity:** source zip SHA-256 values verified against Binance's
  published `.CHECKSUM` files; the repo CSV's own SHA-256 and the full
  provenance record are in `data/MANIFEST.md`.
- The Step 3 synthetic fixture (`parity/btcusdt_15m_fixture.json`) is
  unchanged and still backs the Rust/Pirbaba parity check. It remains
  invented prices and proves plumbing only; no Step 4 measurement uses
  it.
- CI reads the committed CSV only. CI never needs live network, and no
  test fetches the archive.

Why the archive and not a testnet fetch: a live fetch from the build VM
to `testnet.binance.vision` returned HTTP 451 in Step 3, and testnet
klines are not real market history in any case. The public archive is
real recorded spot data; using it for backtesting does not change the
execution boundary, which stays testnet-only with live refused.

## Walk-forward protocol

The measurement protocol is fixed before results are read:

- **Folds:** train 30 days, test 7 days, step 7 days. Over the 91-day
  dataset that yields **8 folds**. Each fold's test window starts where
  its train window ends; consecutive folds advance by one test window,
  so test windows do not overlap and no test bar is scored twice.
- **Parameter grid:** fast period in `[5, 9, 12, 21]`, slow period in
  `[21, 30, 50, 100]`, keeping only pairs with `fast < slow`.
- **Selection on train only:** for each fold, every grid pair is scored
  on the train window and the best pair is chosen. The test window is
  then scored exactly once with that pair. Test data never influences
  parameter choice — that is the point of the exercise, and any code
  path that lets it do so is a bug, not a tuning opportunity.
- **Signals and fills (no look-ahead):** simple moving averages of
  close prices; a cross is computed on closed bar *t* and fills at bar
  *t+1* open. Warm-up bars produce no signal and are not seeded with
  future data.
- **Long-only:** buy on a bullish cross when flat, sell on a bearish
  cross when holding, never short. An open position at the end of a
  test window is marked at the last close, not force-closed.
- **Costs:** default fee 10 bps per side plus slippage 5 bps adverse
  per side — **15 bps total cost per side**. Fees are charged on both
  legs; slippage adjusts each fill adversely.
- **Sensitivity:** the same walk-forward is re-scored at total cost per
  side of **0 / 5 / 10 / 15 / 20 bps**, so the result's dependence on
  the cost assumption is visible rather than buried in one number. The
  0 bps row is a diagnostic bound, not an achievable cost.
- **Benchmark:** buy-and-hold over the same out-of-sample span, so the
  strategy is compared against doing nothing clever with the same
  capital over the same bars.

## Measured result (coordinator Python check)

Measured by the coordinator in Python over
`data/btcusdt_15m_recorded.csv` under the protocol above, before the
Rust implementation of this step is CI-verified:

- **8 folds**, out-of-sample compounded return **about −18%** at
  15 bps total cost per side.
- **Buy-and-hold** over the same out-of-sample span: **about −24%**.

Read that plainly: on this dataset, with these rules and these costs,
the walk-forward strategy **lost money**. Losing less than buy-and-hold
in a falling market is mostly what being flat part of the time does; it
is not an edge, not alpha, and not a reason to trade. The numbers are
approximate (coordinator check, not yet reproduced by CI-verified Rust
code), they cover one symbol, one timeframe, one 91-day window, and
one strategy family, and they say nothing about any other period. If
the Rust implementation, once CI-green, reproduces different numbers,
the Rust numbers on the exact commit replace these and the difference
gets explained, not smoothed over.

No other performance number belongs in this step's report unless it
states dataset, date range, parameters, costs, and fold protocol next
to it, per `docs/BACKTEST_HONESTY.md`.

## Scope

In scope for Step 4:

1. **Recorded-data loading and validation** for
   `data/btcusdt_15m_recorded.csv` (15m-aligned, strictly increasing,
   gap-checked, OHLCV sanity — malformed data is an error, never
   silently repaired).
2. **Backtest depth** over recorded data: the Step 3 long-only
   fees/slippage summary generalised to the recorded series, with
   per-trade and equity-curve detail sufficient to audit a result.
3. **Walk-forward engine:** fold construction (30d/7d/7d), grid search
   on train windows only, single scoring pass per test window,
   out-of-sample aggregation across folds.
4. **Cost sensitivity:** re-scoring at 0/5/10/15/20 bps total cost per
   side, plus the buy-and-hold benchmark over the OOS span.
5. **Parity:** the Pirbaba (Banglish) variant keeps producing identical
   signal output over the Step 3 fixture; any Pirbaba-side walk-forward
   slice is parity-checked the same way before it is claimed.

Explicitly out of scope: API keys or signed requests; order placement
(live or testnet); paper trading; live endpoints; shorting; other
symbols, timeframes, or strategy families as supported surface;
optimising the grid, fold sizes, or cost assumptions after seeing the
result (that would convert the test windows into training data);
the real GUI window; SQLite persistence; WebSocket streaming; and any
performance claim beyond the measured, caveated result above.

## What is real vs stub

Honest inventory. "Real" means implemented and exercised by tests or
the recorded-data path; it does not mean CI-verified until CI is green
on the exact commit.

**Real in Step 4:**

- The recorded dataset itself: `data/btcusdt_15m_recorded.csv`
  (8,736 real BTCUSDT 15m candles, Sep–Nov 2026) with provenance and
  checksums in `data/MANIFEST.md`. This is the step's ground truth and
  it is already committed.
- The walk-forward protocol as specified above, and the coordinator's
  Python measurement of it (≈ −18% OOS compounded at 15 bps/side vs
  ≈ −24% buy-and-hold, 8 folds). Real as a measurement; approximate,
  and owed a CI-verified Rust reproduction.
- Everything Step 3 delivered and CI-verified: testnet-only fetch,
  CSV candle store + audit log, deterministic replay, long-only
  backtest summary, Rust/Pirbaba fixture parity, `live`/`paper`
  refusals. See `docs/STEP3.md`.
- New Step 4 modules written by this wave across the crates
  (recorded-data loading, fold/grid/walk-forward logic, sensitivity
  and benchmark reporting). Until the coordinator wires them into each
  crate's `lib.rs` and CI passes on that tree, they are written, not
  working, and this document does not count them as delivered
  behaviour.

**Stub, model-only, or absent:**

- **GUI:** still a state/model shell in `crates/gui`. No egui window,
  chart, or interactive control; that is the named GUI step.
- **Paper trading:** still refused by the CLI. No simulated order
  lifecycle, no fills against a feed — walk-forward results do not
  unlock it; it lands in its own named step with risk gating.
- **Orders:** none, anywhere — no order type reaches any venue, and
  there is no signed-request code to send one with.
- **SQLite:** not present. Persistence is still the CSV store and
  audit log; `crates/store` remains model/helpers.
- **Kill switch:** modelled in the `risk` crate and exercised by the
  parity check, but there is still no long-running session for the CLI
  `kill` command to stop.
- **Streaming:** no WebSocket feed. Fetch remains one-shot testnet
  REST via `curl`; the recorded archive is a committed file, not a
  feed, and nothing refreshes it automatically.
- **Risk gating of trades:** walk-forward scoring does not pass
  simulated trades through the `risk` crate (no position cap, daily
  loss limit, or drawdown guard). It measures the raw strategy; it is
  not a simulation of how the bot would be allowed to trade.
- **Live testnet fetch:** still unverified from a reachable network
  (HTTP 451 from the build VM in Step 3). Step 4's archive data does
  not close that item.

## Gates

Step 4 closes only when all of the following hold on the same commit;
the owner then decides the next step.

1. **CI green** on Ubuntu, Windows, and macOS: `cargo fmt --all
   --check`, clippy with `-D warnings`, `cargo test --workspace`,
   `cargo build --workspace`. CI is the only judge; no local build,
   test, or lint run counts as proof.
2. **Recorded data intact:** `data/btcusdt_15m_recorded.csv` matches
   the SHA-256 in `data/MANIFEST.md`, loads with 8,736 candles, no
   gaps, and CI reads it offline.
3. **Walk-forward reproduced in Rust:** the CI-verified implementation,
   run over the recorded CSV under the fixed protocol (30d/7d/7d,
   grid fast `[5, 9, 12, 21]` × slow `[21, 30, 50, 100]`, `fast <
   slow`, train-only selection, 15 bps/side default), produces 8 folds
   and OOS/buy-and-hold figures that match the coordinator's Python
   check (≈ −18% vs ≈ −24%) within rounding — or the discrepancy is
   found, explained, and the corrected numbers reported.
4. **Sensitivity reported:** OOS results at 0/5/10/15/20 bps total cost
   per side are printed alongside the headline figure, not omitted
   because they look worse.
5. **No look-ahead:** tests or inspection show signals use closed bars
   only, fills are next-open, warm-up is unseeded, and test windows
   cannot influence parameter selection.
6. **Parity green:** the `pirbaba-parity` CI job still diffs both
   variants against `parity/expected.txt` with no difference.
7. **Safety rules intact:** only default base URL is the Binance Spot
   testnet; no API key material anywhere; `live` refuses with exit
   code 2; `paper` refuses; no order-placement code path exists.
8. **Honest reporting:** the step report states the CI verdict, the
   measured OOS result with dataset, range, grid, and costs attached,
   the buy-and-hold comparison, and the limits below. Agent, line, and
   module counts are not reported as progress, and a negative result
   is reported as negative.

If any gate fails, Step 4 is not done, whatever else was written.

## Known limits carried forward

- **One window, one regime.** 91 days of one symbol in a falling
  market. Eight 7-day test folds is a small sample; fold outcomes will
  be dominated by a few moves. Nothing here generalises to other
  periods, symbols, or timeframes.
- **Grid selection can still overfit the train window.** Walk-forward
  removes test-set leakage; it does not make the chosen parameters
  good. If selected pairs jump around between folds, that instability
  is itself a finding and should be reported, not averaged away.
- **Cost model is an assumption.** 10 bps fee + 5 bps slippage per side
  is a modelling choice, not a quote from any venue; the sensitivity
  rows exist because the conclusion may flip with costs. Real fills
  also face spread, partial fills, and latency, none modelled here.
- **No risk layer.** Position sizing is effectively all-in/all-out
  long-only with no caps or loss limits, so drawdown figures describe
  the raw strategy, not a deployable configuration.
- **`f64` arithmetic** in the summary/scoring paths; the parity path
  compares integer cents. Decimal money remains the rule for amounts
  representing money in the core model, and tightening this is owed
  before any number is quoted outside this repo's own reporting.
- **Drawdown sampling** inherited from Step 3 (fill-bar sampling in the
  summary path) can understate intra-trade drawdown; treat it as a
  summary statistic, not a risk measure, until bar-by-bar equity
  marking is verified in the walk-forward path.
- **The dataset is static.** Nothing appends new months; extending the
  recorded range is a deliberate, manifest-updating act, not a cron
  job, and re-running walk-forward on extended data is a new
  measurement with new numbers.

See `docs/CHARTER.md` for the charter, `docs/ROADMAP.md` for the step
sequence and gates, `docs/STEP3.md` for the previous step,
`docs/BACKTEST_HONESTY.md` for the rules any backtest number must obey,
`data/MANIFEST.md` for dataset provenance, and `parity/README.md` for
the fixture and parity contract.
