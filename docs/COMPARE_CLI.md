# CLI — Step 5 command: `strategy-compare`

Step 5 adds one offline command to the `trading-bot` binary
(`crates/cli`, logic in `crates/cli/src/main.rs`, engine in
`crates/backtest/src/strat_engine.rs`): `strategy-compare`. It runs the
four Step 5 strategy families over the committed 12-month recorded
dataset under one shared walk-forward gate and prints the comparison.
It reads a file and prints measurements; it does nothing else.

Hard limits, true for this command as for every command in the binary:

- **No API keys, no orders.** Nothing reads, asks for, or sends a key
  or signature, and the command places or prepares no order anywhere,
  testnet included. Execution remains Binance Spot **testnet-only**;
  this command does not execute at all.
- **Live is refused**, exactly as in earlier steps: `trading-bot live`
  prints a refusal and exits 2. There is no flag, config value, or
  environment variable that points the CLI at a live endpoint.
- **No profit or accuracy claim.** Numbers printed by this command
  describe one recorded window under stated cost assumptions, nothing
  more. A strategy whose out-of-sample (OOS) compounded return is
  negative is reported as negative, and `passed=false` is a normal,
  reportable outcome.
- **Zero external dependencies.** The workspace still builds with no
  external crates; the recorded CSV is parsed by code in this
  repository.

Until GitHub Actions CI is green on the exact commit containing this
document, treat the behaviour below as written, not verified. CI uses
the committed dataset file only and never depends on live network.

## The recorded dataset

The default input is `data/btcusdt_15m_recorded.csv`, extended in
Step 5 to twelve months of real recorded historical data (not the
synthetic Step 3 fixture):

- Source: Binance public historical archive, `data.binance.vision`,
  spot monthly klines `BTCUSDT/15m`, each source zip's SHA-256
  verified against Binance's published `.CHECKSUM` file before use.
  Provenance and checksums live in `data/MANIFEST.md` (see also
  `docs/RECORDED_DATA.md` and `docs/DATASET_PROVENANCE.md`).
- Period: 2025-12-01 00:00 UTC to 2026-11-30 23:45 UTC (365 days),
  **35,040 candles**, 900,000 ms (15m) spacing.
- Columns: `open_time_ms,open,high,low,close,volume`, one header row.

Twelve months of one symbol at one interval is a longer sample, not a
large one: at most a handful of regime changes. Anything measured
here is a statement about this dataset, not about BTCUSDT in general
and not about the future. Recommended order: run
`trading-bot dataset-verify` first (see `docs/WF_CLI.md`) to check
integrity, then `strategy-compare`. The compare command parses and
validates the CSV itself, but it does not check the checksum or gap
count — that is `dataset-verify`'s job.

## Invocation

```text
trading-bot strategy-compare [--data PATH]
                             [--strategy ma|rsi|rsi-regime|buy-hold|all]
                             [--fee-bps N] [--slippage-bps N]
                             [--csv] [--folds]
```

| Option | Default | Meaning |
| --- | --- | --- |
| `--data PATH` | `data/btcusdt_15m_recorded.csv` | Recorded candle CSV |
| `--strategy NAME` | `all` | Which family to run: `ma`, `rsi`, `rsi-regime`, `buy-hold`, or `all` (the four in that order) |
| `--fee-bps N` | 10 | Fee per side, basis points |
| `--slippage-bps N` | 5 | Adverse slippage per fill, basis points |
| `--csv` | off | Print one CSV row per family instead of the text report |
| `--folds` | off | In text mode, also print one line per fold per family |

Parser behaviour is the same as the rest of the binary (see
`docs/CLI_STEP3.md` and `docs/WF_CLI.md`): options are space-separated
pairs (`--fee-bps 10`); the `--flag=value` form is **not** supported;
an unrecognised option is silently ignored; an option given without a
following value silently falls back to its default. Two exceptions
error out (exit 3): a non-numeric value for `--fee-bps` or
`--slippage-bps`, and an unknown `--strategy` value
(`unknown --strategy <value> (expected ma|rsi|rsi-regime|buy-hold|all)`).
Paths are relative to the current working directory, so run from the
repository root unless you pass an explicit `--data` path.

Note what is **not** configurable: the walk-forward geometry is fixed
in the command — train 30 days, test 7 days, step 7 days — and the
parameter grids are fixed (below). Unlike `walk-forward`, there are no
`--train-days`/`--test-days`/`--step-days` flags here; the gated
Step 5 configuration is the only configuration. Changing
`--fee-bps`/`--slippage-bps` changes the cost assumption and is
exploratory arithmetic, not a supported surface; the defaults
(10 + 5 = 15 bps per side) are the gated costs.

Examples:

```text
trading-bot strategy-compare
trading-bot strategy-compare --strategy rsi-regime --folds
trading-bot strategy-compare --csv
trading-bot strategy-compare --fee-bps 0 --slippage-bps 0
```

The last example is a frictionless counterfactual, not an achievable
setting; it exists to separate cost drag from signal, the same role
the 0 bps line plays in the sensitivity block.

## Method, exactly as implemented

- **Folds:** rolling walk-forward at 96 bars/day — train 30 days
  (2,880 bars), test the following 7 days (672 bars), step 7 days,
  repeat while a full train+test window fits. On the committed
  35,040-candle dataset that yields **47 folds**.
- **Selection:** per fold and per family, parameters are selected from
  that family's grid **using the training window only**. The chosen
  parameters then run unchanged over the test window; test data never
  influences selection. Buy-and-hold has no parameters and nothing to
  select; it is measured over the same test windows as the benchmark.
- **Grids (fixed before results existed):**
  - `ma` — MA crossover, fast ∈ {5, 9, 12, 21} × slow ∈ {21, 30, 50,
    100}, fast < slow: **15 pairs** (the Step 4 baseline).
  - `rsi` — Wilder RSI mean-reversion, period ∈ {7, 14}, buy on a
    cross below {25, 30, 35}, exit at RSI ≥ {50, 60}, or a 300 bps
    stop-loss, or a 96-bar max hold: **12 combos**.
  - `rsi-regime` — the same 12 combos × three regime filters
    (EMA200 slope up over 96 bars; ADX14 < 25 ranging; ATR14/close
    ≤ 0.004 volatility gate): **36 combos**.
  - `buy-hold` — buy-and-hold benchmark per fold: **1** (no grid).
- **Trading model:** long-only, no look-ahead, no shorting, no
  leverage. A signal on closed bar *t* fills at bar *t+1*'s open,
  adjusted adversely by slippage; fees are charged on both legs.
  Default total cost is 15 bps per side (10 fee + 5 slippage). These
  cost figures are modelling assumptions, not a claim about any
  venue's current rates, and the model has no partial fills, no
  funding, no latency, and no market impact.
- **Pass gate:** a strategy passes only if its OOS compounded return
  (compounded across the 47 test windows) is **positive after
  costs**. Beating buy-and-hold while losing money is not a pass;
  losing less than buy-and-hold in a downtrend is not evidence of an
  edge — a strategy that is often flat mechanically does that.
- **Multiple testing:** 63 parameter combinations across the three
  grids and 47 selection events means best-of-grid bias applies: the
  train return of each fold's winner is an in-sample maximum, not an
  expectation, and with this many combinations some will look good on
  any given window by chance. The text report prints this warning on
  every run (`multiple_testing=...`). Read `mean_is_oos_gap_pp` and
  `distinct_params` (below) as overfitting diagnostics, not as
  quality scores.

## Text output (default)

`key=value` lines: a four-line header, then per family one summary
line followed by its five-line cost-sensitivity block (and, with
`--folds`, its per-fold lines between the summary and the sensitivity
block), then a closing note:

```text
strategy_compare=ok symbol=BTCUSDT interval=15m source=recorded-archive-12m
candles=<n> train_days=30 test_days=7 step_days=7 fee_bps=<fee> slippage_bps=<slip>
pass_gate=oos_compounded_positive_after_costs
multiple_testing=63 combos across ma/rsi/rsi-regime grids, 47 selection events; best-of-grid bias applies
strategy=<label> grid=<n> folds=<n> oos_compounded_pct=<pct> benchmark_pct=<pct> trades=<n> win_rate_pct=<pct> positive_folds=<k>/<n> mean_is_oos_gap_pp=<pp> distinct_params=<n> passed=<true|false>
sensitivity strategy=<label> cost_bps_per_side=0 oos_compounded_pct=<pct>
sensitivity strategy=<label> cost_bps_per_side=5 oos_compounded_pct=<pct>
sensitivity strategy=<label> cost_bps_per_side=10 oos_compounded_pct=<pct>
sensitivity strategy=<label> cost_bps_per_side=15 oos_compounded_pct=<pct>
sensitivity strategy=<label> cost_bps_per_side=20 oos_compounded_pct=<pct>
note=measured on recorded Dec 2025-Nov 2026 only; negative is reported as negative; not a profit claim
```

Summary-line fields:

| Field | Meaning |
| --- | --- |
| `strategy` | Family label: `ma`, `rsi`, `rsi-regime`, or `buy-hold` |
| `grid` | Parameter combinations searched per fold (15 / 12 / 36 / 1) |
| `folds` | Walk-forward folds run (47 on the committed dataset) |
| `oos_compounded_pct` | OOS returns compounded across all test windows, percent, after costs — the pass-gate number |
| `benchmark_pct` | Buy-and-hold compounded over the same test windows, percent |
| `trades` | Total OOS trades across all folds |
| `win_rate_pct` | Winning trades as a percent of `trades` (0.0 if no trades) |
| `positive_folds` | Folds with a positive OOS return, as `<k>/<folds>` |
| `mean_is_oos_gap_pp` | Mean train-minus-test return gap across folds, percentage points; a large positive gap is the signature of selection overfitting |
| `distinct_params` | How many distinct parameter sets were chosen across the 47 folds; near-47 means selection is chasing noise fold to fold |
| `passed` | `true` only if `oos_compounded_pct` is positive after costs |

Percentages print with two decimals (`win_rate_pct` with one). The
sensitivity block re-runs the family's whole walk-forward, selection
included, at total costs of 0/5/10/15/20 bps per side, so you can see
how much of the result is cost drag versus signal. The 15 bps line
matches the default gated cost; the 0 bps line is a frictionless
counterfactual, not an achievable setting. Sensitivity lines print
even for `buy-hold`.

With `--folds`, each family additionally prints one line per fold,
after its summary line and before its sensitivity block:

```text
fold=<k> strategy=<label> chosen=<params> train_pct=<pct> oos_pct=<pct> trades=<n> benchmark_pct=<pct>
```

`chosen` is the parameter set selected on that fold's training
window, labelled as `MA <fast>/<slow>` (e.g. `MA 9/21`),
`RSI p<period> buy<threshold> sell<threshold>` (e.g.
`RSI p14 buy30 sell50`), the same with a regime suffix for
`rsi-regime` (`ema-slope`, `adx-range`, or `atr-gate`), or
`buy-and-hold`. `train_pct` is that parameter set's in-sample return
on the training window — an in-sample maximum over the grid, quoted
so the train/test gap is visible fold by fold, not as an expectation.
`oos_pct` and `benchmark_pct` are the strategy and buy-and-hold
returns on that fold's test window. Because `chosen` contains spaces,
fold lines are for human reading; use `--csv` for scripts.

## CSV output (`--csv`)

One header row plus one row per family, and nothing else — no header
block, no sensitivity block, no note:

```text
strategy,grid_size,folds,oos_compounded_pct,benchmark_pct,trades,wins,win_rate_pct,positive_folds,mean_is_oos_gap_pp,distinct_params,passed
```

Field meanings match the text summary, with two differences: `wins`
(the count of winning trades) is included alongside `trades`, and
`positive_folds` is the bare count rather than `<k>/<folds>`.
Percentages print with four decimals (`win_rate_pct` with two), and
`passed` prints as `true`/`false`. `--folds` has no effect in CSV
mode; per-fold detail is text-mode only. CSV mode is script-friendly,
but the disclaimer then lives only in this document: whoever consumes
the CSV owns the interpretation, including the multiple-testing
warning and the pass gate.

## Measured results on the recorded window

The coordinator fills these in from the verified run; until then no
result is claimed and the placeholders below are literal.

| Family | Grid | Folds | OOS compounded % | Benchmark % | Trades | Win rate % | Positive folds | Passed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `ma` | 15 | 47 | -53.85 | -41.51 | 265 | 22.3 | 12/47 | false |
| `rsi` | 12 | 47 | -53.33 | -41.51 | 158 | 47.5 | 14/47 | false |
| `rsi-regime` | 36 | 47 | -21.73 | -41.51 | 81 | 46.9 | 10/47 | false |
| `buy-hold` | 1 | 47 | -41.51 | -41.51 | 47 | n/a | n/a | false |

Cost sensitivity (OOS compounded % at 0/5/10/15/20 bps per side) and
the overfitting diagnostics (`mean_is_oos_gap_pp`, `distinct_params`)
per family: measured (coordinator reference, CI-gated): MA -53.85%, RSI -53.33%, RSI+regime -21.73%, buy-and-hold -41.51% OOS compounded at 15 bps/side; all families FAIL the pass gate — see docs/RESULTS_STEP5.md. The full measured write-up,
including the honest verdict per family, lives in
`docs/RESULTS_STEP5.md`.

Whatever the numbers turn out to be: 47 folds over one year of one
symbol cannot distinguish skill from luck on their own, a pass on
this window is not a prediction, and a fail is reported as a fail.
No profit, accuracy, or future-performance claim is made or implied.
The value of the command is the measured, reproducible comparison:
recorded data with checksums, train-only selection, no look-ahead,
explicit costs, a stated pass gate, and a sensitivity table.

## Exit codes

Same three codes as the rest of the binary (see `docs/CLI_STEP3.md`
for the full table):

| Code | Meaning here |
| --- | --- |
| 0 | `strategy-compare` completed (regardless of whether any strategy passed — `passed=false` is a result, not an error) |
| 2 | Live trading refused (`live` only; this command never emits it) |
| 3 | Error: unreadable or unparseable dataset, non-numeric `--fee-bps`/`--slippage-bps` value, or unknown `--strategy` value |

Errors print `error: <message>` to stderr. Note that a dataset too
short to fill one fold is not separately range-validated here; treat
any run over non-committed data as exploratory and check the printed
`candles=` and `folds=` fields before reading anything into the
percentages.
