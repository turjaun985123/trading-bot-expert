# Step 3 — BTCUSDT 15m MA Crossover

Status as of 2026-12-19: Step 3 is being built. Until GitHub Actions CI
is green on the exact commit that contains this document and the code it
describes, Step 3 is **unverified** — written is not working. This
document is an overview, not a result: it makes no profit or accuracy
claim, and no number in it is evidence that the strategy works.

## Owner gate for this step

The owner set the Step 3 target on 2026-12-19:

- **Symbol:** `BTCUSDT`
- **Timeframe:** 15m candles
- **First strategy:** moving-average crossover, fast SMA 9 / slow SMA 21
- **Venue:** Binance Spot **testnet only** (`testnet.binance.vision`)
- **No API keys, no orders, live refused.** Public market data only;
  nothing in Step 3 places, simulates placing, or prepares to place an
  order on any venue, testnet included.

This pulls the first strategy forward into the market-data step: the
original sequence in `docs/ROADMAP.md` had market data + storage +
replay as Step 3 and indicators + first strategy + backtester as
Step 4. The owner's Step 3 order combines a narrow slice of both —
one symbol, one timeframe, one strategy, replayed and summarised over
a fixture — so the data path is proven end to end on something real.
It does not complete the roadmap's Step 4: there is no general
event-driven backtester over arbitrary data, no walk-forward
validation, and no paper trading in this step. The roadmap's later
steps (risk-gated paper trading, complete CLI, GUI window,
walk-forward + soak, and a live-readiness review only if the owner
orders it) are unchanged and none of them starts on its own.

## Scope

In scope for Step 3:

1. **Fetch** public BTCUSDT 15m klines from the Binance Spot testnet.
2. **Store** fetched candles persistently, merged and deduplicated by
   open time, with an append-only audit log of fetch/replay/backtest
   runs.
3. **Replay** a candle series deterministically through the MA
   crossover (fast 9 / slow 21 by default) and print each cross event.
4. **Backtest summary** over the same series: long-only, fees and
   slippage modelled, no look-ahead (a cross on closed bar *t* fills
   at bar *t+1* open).
5. **Parity:** the Rust variant and the Pirbaba (Banglish) variant
   produce byte-identical signal output over the same fixture, diffed
   against `parity/expected.txt` in CI.

Explicitly out of scope: API keys or signed requests of any kind;
order placement (live or testnet); paper trading; live Binance
endpoints; other symbols, timeframes, or strategies as supported
surface (flags exist for MA periods, but BTCUSDT 15m 9/21 is the only
gated configuration); the real GUI window; SQLite persistence;
WebSocket streaming; and any performance claim.

## The strategy, exactly as implemented

- Simple moving averages of **close** prices: fast period 9, slow
  period 21 (overridable with `--fast` / `--slow`, requiring
  `0 < fast < slow`).
- Warm-up: no signal exists until the slow average does, i.e. the
  first 20 bars produce nothing. Warm-up bars are not seeded with
  future data.
- A **bullish cross** is the fast SMA moving from at-or-below to above
  the slow SMA between consecutive closed bars; a **bearish cross** is
  the reverse. Bars where the two averages are exactly equal do not
  change the recorded side.
- The final signal label is `LONG` when fast > slow on the last bar,
  otherwise `SHORT`. That label is a statement about the averages, not
  a position: the backtest summary is **long-only** — it buys on a
  bullish cross when flat and sells on a bearish cross when holding,
  and never shorts.
- Backtest defaults: starting equity 10,000 (quote units), fee 10 bps
  per side, slippage 5 bps adverse on each fill, fills at the next
  bar's open adjusted by slippage, fees charged on both legs. All
  three are flags (`--equity`, `--fee-bps`, `--slippage-bps`); the
  defaults are assumptions for arithmetic, not a claim about any
  venue's current rates.
- The summary prints trades, wins, total fees, start/final equity,
  net percent, max drawdown percent (sampled at fill bars, not every
  bar), and any open position quantity. An open position at the end
  is marked at the last close, not force-closed, and does not count
  as a trade or a win.

These are deliberately the simplest honest rules. MA crossover on
15m BTCUSDT is a first strategy to prove the pipeline, not a
researched edge; whether it has any edge after costs is unknown and
Step 3 does not measure it on real market data (see the fixture note
below).

## Data: testnet fetch and the synthetic fixture

- `fetch` builds one fixed URL —
  `https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=N`
  with `N` in 1..=1000 (default 100) — and delegates HTTPS to the
  system `curl` binary, because the workspace currently has zero
  external crates. No shell is involved, no key or signature is sent,
  and the host cannot be changed by flag, config, or environment.
  The raw response is written to `data/btcusdt_15m_testnet.json`
  (or `--out PATH`) only after it parses and validates.
- Validation on every load (fetch, replay, backtest): non-empty,
  15m-aligned open times, strictly increasing timestamps, and OHLCV
  sanity (high ≥ open/close ≥ low, positive open, non-negative
  volume). Malformed data is an error, never silently repaired.
- **The committed fixture is synthetic.** `parity/btcusdt_15m_fixture.json`
  holds 120 candles in Binance klines JSON shape, generated
  2026-12-19 and labelled synthetic testnet-shaped data in
  `parity/README.md`. It is **not** recorded market data: a live fetch
  from the build VM to `testnet.binance.vision` returned HTTP 451,
  and CI must never depend on live network. Any replay or backtest
  number produced from this fixture describes invented prices and
  proves only that the arithmetic and plumbing behave — nothing about
  BTCUSDT, the strategy, or profitability.
- CI therefore runs entirely offline against the fixture. A successful
  live testnet fetch from a network where the testnet is reachable is
  still owed as a manual check; until it happens, the fetch path is
  verified only against fixture-shaped responses and unit tests.

## Commands

The CLI binary is `trading-bot` (`crates/cli`). Step 3 surface:

| Command | What it does | Orders? |
| --- | --- | --- |
| `fetch [--limit N] [--out PATH]` | Testnet klines via `curl`, validate, save raw JSON, merge into the candle store, audit-log the run | No |
| `replay [--fixture PATH] [--fast N] [--slow N]` | Deterministic MA-crossover replay; prints each cross with bar index, open time, close | No |
| `backtest-summary [--fixture PATH] [--fast N] [--slow N] [--fee-bps N] [--slippage-bps N] [--equity N]` | Long-only fees+slippage summary described above (`backtest` is an alias) | No |
| `status` | Prints testnet-only status, symbol/interval/strategy, orders disabled, live refused | No |
| `kill` | Prints that the kill switch is armed and no session is running — there is no running session to kill in Step 3 | No |
| `paper` | Refused: paper trading lands in its own named step | No |
| `live` | Refused, exit code 2: testnet/paper only until explicit owner approval | No |

Default input for `replay` and `backtest-summary` is
`parity/btcusdt_15m_fixture.json`. Exit codes: 0 on success, 2 for
the `live` refusal, 3 for other errors (bad flags, unreadable or
invalid fixture, failed fetch).

## What is real vs stub

Honest inventory. "Real" means implemented and exercised by tests or
the fixture path; it does not mean CI-verified until CI is green on
the exact commit.

**Real in Step 3:**

- CLI `fetch` / `replay` / `backtest-summary` / `status` / `kill`
  logic in `crates/cli/src/main.rs`, including klines-JSON parsing,
  series validation, cross detection, and the fees/slippage summary.
- Persistent candle store as a CSV file (`data/btcusdt_15m_candles.csv`)
  merged by open time with deduplication and sorting, plus an
  append-only `data/audit.log`. This is a file store, not a database.
- Parity binary (`crates/cli/src/bin/parity.rs`) and the Pirbaba
  Banglish variant (`pirbaba/main.prr`) producing identical output
  over the fixture: 120 candles, final signal `SHORT`, 5 crosses,
  risk check `OK` (position 1 against max 10, kill switch off), with
  SMA values compared in integer cents so float formatting cannot
  drift between variants. See `parity/expected.txt`.
- Library crates from the Step 2 foundation — `core` (candles,
  indicators, strategy signals), `risk` (sizing, loss/drawdown
  guards, kill-switch state), `backtest` (fee/slippage/metric
  helpers), `brokers/binance` (testnet endpoint config and
  market-data types) — with unit/property tests. Note the CLI's
  Step 3 path currently implements its replay/backtest arithmetic in
  the binary itself rather than calling through every library helper;
  consolidating that is later work, not a Step 3 claim.
- New Step 3 modules written by this wave across the crates. Until
  the coordinator wires them into each crate's `lib.rs` and CI passes
  on that tree, they are written, not working, and this document does
  not count them as delivered behaviour.

**Stub, model-only, or absent:**

- **GUI:** `crates/gui` is a state/model shell. There is no egui
  window, chart, or interactive control; that is the named GUI step.
- **Paper trading:** refused by the CLI. No simulated order lifecycle,
  no fills against a feed.
- **Orders:** none, anywhere — no order type reaches any venue, and
  there is no signed-request code to send one with.
- **SQLite:** not present. `crates/store` holds the audit-record
  model and storage helpers; the Step 3 persistence that actually
  runs is the CLI's CSV store and audit log above.
- **Kill switch:** the `risk` crate models kill-switch state and the
  parity check exercises it, but `kill` in the CLI only reports that
  no session is running. There is no long-running process for it to
  stop yet.
- **Streaming:** no WebSocket feed, no reconnect logic, no live
  candle updates. Fetch is one-shot REST via `curl`; if `curl` is not
  installed, `fetch` fails with that explanation and fixture replay
  still works.
- **Risk gating of trades:** the backtest summary does not pass
  simulated trades through the `risk` crate (no position cap, daily
  loss limit, or drawdown guard is applied to it). Risk-gated
  execution is the paper-trading step's gate, and Step 3 does not
  claim it early.

## Gates

Step 3 closes only when all of the following hold on the same commit;
the owner then decides the next step.

1. **CI green** on Ubuntu, Windows, and macOS: `cargo fmt --all
   --check`, clippy with `-D warnings`, `cargo test --workspace`,
   `cargo build --workspace`. CI is the only judge; no local build,
   test, or lint run counts as proof.
2. **Parity green:** the `pirbaba-parity` CI job diffs both the Rust
   and Pirbaba outputs against `parity/expected.txt` with no
   difference, using the synthetic fixture only — CI has no live
   network dependency.
3. **Deterministic replay:** replaying the named fixture produces the
   same cross events and final signal on every run (5 crosses, final
   signal `SHORT` for the default 9/21 parameters).
4. **Safety rules intact in the merged tree:** the only default base
   URL is the Binance Spot testnet; no API key material anywhere in
   code, config, tests, fixtures, or docs; `live` refuses with exit
   code 2; `paper` refuses; no order-placement code path exists.
5. **Honest reporting:** the step report states the CI verdict, that
   the fixture is synthetic and why (HTTP 451 from the build VM),
   that a live testnet fetch is still unverified from a reachable
   network, and makes no profit or accuracy claim. Agent, line, and
   module counts are not reported as progress.

If any gate fails, Step 3 is not done, whatever else was written.

## Known limits carried forward

- Fixture results say nothing about real BTCUSDT behaviour; the first
  measurement on real (testnet or recorded) data, with fees, slippage,
  date range, and parameters stated, belongs to a later step and will
  be reported as measured on that data only, including if it loses.
- Backtest arithmetic uses `f64` in the CLI summary path; the parity
  path avoids float drift by comparing integer cents. Decimal money
  remains the rule for amounts that represent money in the core
  model, and tightening the summary path is owed before any number
  from it is quoted outside a fixture check.
- Max drawdown in the summary is sampled at fill bars only, so it can
  understate intra-trade drawdown. It is a summary statistic, not a
  risk measure.
- Rate-limit handling for the testnet API is modelled in
  `crates/brokers/binance`, but the one-shot `curl` fetch does not
  retry or back off; a failed fetch is reported and stops. That is
  acceptable for a manual one-shot fetch and is not a feed.
- The Pirbaba variant embeds the fixture close prices as an array
  literal today (see `docs/PIRBABA_PROBLEMS.md`); parity proves the
  signal arithmetic matches, not that Pirbaba can yet fetch or parse
  the fixture file itself.

See `docs/CHARTER.md` for the charter, `docs/ROADMAP.md` for the step
sequence and gates, `docs/BACKTEST_HONESTY.md` for the rules any
future backtest number must obey, and `parity/README.md` for the
fixture and parity contract.
