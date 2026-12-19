# CLI — Step 4 commands: `walk-forward`, `dataset-verify`

Step 4 adds two offline commands to the `trading-bot` binary
(`crates/cli`, logic in `crates/cli/src/main.rs`). Both run over the
committed recorded dataset; neither touches the network.

Hard limits, true for every command on this page:

- **No API keys, no orders.** Nothing reads, asks for, or sends a key
  or signature, and no command places or prepares an order anywhere.
  Execution remains Binance Spot **testnet-only**; these two commands
  do not execute at all — they read a file and print measurements.
- **Live is refused**, exactly as in Step 3: `trading-bot live`
  prints a refusal and exits 2. There is no flag, config value, or
  environment variable that points the CLI at a live endpoint.
- **No profit or accuracy claim.** The measured out-of-sample (OOS)
  result on the recorded window is negative (see below). Numbers
  printed by these commands describe one recorded window under
  stated cost assumptions, nothing more.
- **Zero external dependencies.** The workspace still builds with no
  external crates; the recorded CSV is parsed and hashed (SHA-256)
  by code in this repository.

Until GitHub Actions CI is green on the exact commit containing this
document, treat the behaviour below as written, not verified. CI uses
the committed dataset file only and never depends on live network.

## The recorded dataset

`data/btcusdt_15m_recorded.csv` is real recorded historical data, not
the synthetic Step 3 fixture:

- Source: Binance public historical archive, `data.binance.vision`,
  spot monthly klines `BTCUSDT/15m` (provenance, per-month zip
  checksums, and the repo CSV checksum are in `data/MANIFEST.md`).
- Period: 2026-09-01 00:00 UTC to 2026-11-30 23:45 UTC (91 days),
  **8,736 candles**, no gaps at 900,000 ms (15m) spacing.
- Columns: `open_time_ms,open,high,low,close,volume`, one header row.
- Repo CSV SHA-256:
  `d0dd4a9c2d6aea780f46fa0901f757aeb9678faa7c20485ba0c973d5c339a6ff`.

One 91-day window of one symbol at one interval is a small sample.
It can show that the walk-forward machinery behaves and what it
measured on that window; it cannot establish that the strategy works
in general, in other regimes, or in the future.

## Invocation shape

```text
trading-bot <fetch|replay|backtest-summary|walk-forward|dataset-verify|status|kill|live> [options]
```

Options are space-separated pairs (`--train-days 30`). The
`--flag=value` form is **not** supported by the binary's parser, an
unrecognised option is silently ignored, and an option given without
a following value silently falls back to its default — the same
parser behaviour as Step 3 (see `docs/CLI_STEP3.md`). A non-numeric
value for a numeric option is an error (exit 3). Paths are relative
to the current working directory, so run from the repository root
unless you pass explicit `--data` paths.

Recommended order: verify the dataset first, then run the
walk-forward. `walk-forward` parses and validates the CSV itself,
but it does not check the checksum or gap count — that is
`dataset-verify`'s job.

## `dataset-verify` — integrity check before trusting numbers

```text
trading-bot dataset-verify [--data PATH]
```

- `--data PATH`: CSV to verify, default
  `data/btcusdt_15m_recorded.csv`.
- Read-only: it writes nothing, appends no audit line, and touches
  no network.
- It reads the raw bytes, computes their SHA-256, parses the CSV,
  counts spacing gaps against the 15m interval, and checks that
  every open time is 15m-aligned. Output is `key=value` lines:

  ```text
  dataset=<path>
  candles=<n>
  first_open_time_ms=<ms>
  last_open_time_ms=<ms>
  gaps=<n>
  aligned_15m=true|false
  sha256=<hex>
  sha256_matches_manifest=true|false
  ```

  For the committed dataset the expected values are `candles=8736`,
  `gaps=0`, `aligned_15m=true`, and `sha256_matches_manifest=true`
  with the checksum quoted above. `first_`/`last_open_time_ms` lines
  are omitted only if the file parses to zero candles.
- Exit behaviour: exit 0 when there are no gaps and every candle is
  aligned. If gaps exist or alignment fails, the lines above still
  print, then an `error:` message goes to stderr and the exit code
  is 3. An unreadable or unparseable file is also exit 3, before any
  output.
- Honest limit: `sha256_matches_manifest` compares against the
  checksum compiled into the binary for the committed dataset. If
  you point `--data` at a different (e.g. newer) recorded file, it
  will print `false` even for a perfectly valid dataset — read it as
  "this is byte-identical to the committed Sep–Nov 2026 file", not
  as a general validity verdict. Note also that a checksum mismatch
  alone does **not** fail the command; only gaps or misalignment do.
  Scripts that need byte-identity must check the printed field.

## `walk-forward` — parameters chosen on train, measured on test

```text
trading-bot walk-forward [--data PATH] [--train-days N] [--test-days N]
                         [--step-days N] [--fee-bps N]
                         [--slippage-bps N] [--csv]
```

Defaults are the gated Step 4 configuration:

| Option | Default | Meaning |
| --- | --- | --- |
| `--data PATH` | `data/btcusdt_15m_recorded.csv` | Recorded candle CSV |
| `--train-days N` | 30 | Training window per fold (2,880 bars) |
| `--test-days N` | 7 | Out-of-sample test window per fold (672 bars) |
| `--step-days N` | 7 | Roll forward between folds (672 bars) |
| `--fee-bps N` | 10 | Fee per side, basis points |
| `--slippage-bps N` | 5 | Adverse slippage per fill, basis points |
| `--csv` | off | Print per-fold CSV instead of the text report |

Method, exactly as implemented:

- Rolling folds over the recorded series at 96 bars/day: train
  30 days, test the following 7 days, step 7 days, repeat while a
  full train+test window fits. On the committed 91-day dataset that
  yields **8 folds**. If the data cannot fill even one fold, the
  command errors (exit 3, `not enough candles for one walk-forward
  fold`) rather than reporting a partial fold.
- Per fold, the MA-crossover parameters are selected from the grid
  fast ∈ {5, 9, 12, 21}, slow ∈ {21, 30, 50, 100}, fast < slow,
  **using the training window only**. The chosen pair is then run
  unchanged over the test window; test data never influences
  selection. That separation is the point of the exercise — and its
  limit: selection still optimises over 15 combinations on 30 days,
  so the train return of the winner is an in-sample maximum, not an
  expectation.
- Trading model: long-only, no look-ahead. A cross on closed bar
  *t* fills at bar *t+1*'s open, adjusted adversely by slippage;
  fees are charged on both legs. Default total cost is therefore
  15 bps per side (10 fee + 5 slippage). It never shorts. These
  cost figures are modelling assumptions, not a claim about any
  venue's current rates, and the model has no partial fills, no
  funding, no latency, and no market impact.
- Per-fold OOS metrics: return, trade count, win rate, expectancy,
  profit factor, max drawdown, and Sharpe ratio, all computed on
  the test window only.

Text output (default) is `key=value` lines: a header
(`walk_forward=ok symbol=BTCUSDT interval=15m
source=recorded-archive`), the run configuration, one `fold=` line
per fold with the chosen `fast`/`slow`, `train_pct`, and the OOS
metrics, then the compounded OOS summary, then the cost-sensitivity
block, then a closing note:

```text
oos_compounded_pct=<pct> folds=<n> oos_trades=<n> oos_wins=<n>
sensitivity_cost_bps_per_side=0 oos_compounded_pct=<pct>
sensitivity_cost_bps_per_side=5 oos_compounded_pct=<pct>
sensitivity_cost_bps_per_side=10 oos_compounded_pct=<pct>
sensitivity_cost_bps_per_side=15 oos_compounded_pct=<pct>
sensitivity_cost_bps_per_side=20 oos_compounded_pct=<pct>
note=measured on recorded Sep-Nov 2026 only; not a profit claim
```

The sensitivity block re-runs the whole walk-forward (selection
included) at total costs of 0/5/10/15/20 bps per side, so you can
see how much of the result is cost drag versus signal. The 0 bps
line is a frictionless counterfactual, not an achievable setting.

With `--csv`, output is one header row plus one row per fold
(`fold,fast,slow,train_return_pct,oos_return_pct,oos_trades,
oos_win_rate_pct,oos_expectancy_bps,oos_profit_factor,
oos_max_drawdown_pct,oos_sharpe`) and nothing else — no summary, no
sensitivity block, no note. That makes it script-friendly, but the
disclaimer then lives only in this document: whoever consumes the
CSV owns the interpretation.

Changing `--train-days`/`--test-days`/`--step-days` or the costs
runs the same machinery with different assumptions; only the
defaults above are the gated Step 4 configuration, and results from
other settings are exploratory arithmetic, not a supported surface.
Zero or negative day counts, or windows too large for the data,
surface as the "not enough candles" error or a non-numeric-value
error (exit 3); there is no separate range validation to rely on.

## Measured result on the recorded window (honest summary)

Coordinator's independent check of this configuration on the
committed dataset: **8 folds, OOS compounded about −18%** at the
default 15 bps/side total cost, versus buy-and-hold about **−24%**
over the same OOS span. In plain terms: on Sep–Nov 2026 BTCUSDT
15m, the walk-forward-selected MA crossover lost money out of
sample, somewhat less than simply holding through a falling market.
Losing less than buy-and-hold in a downtrend is not evidence of an
edge — a strategy that is often flat mechanically does that — and
8 folds over one quarter cannot distinguish skill from luck either
way. No profit, accuracy, or future-performance claim is made or
implied. The value of Step 4 is the measured, reproducible pipeline:
recorded data with a checksum, train-only selection, no look-ahead,
explicit costs, and a sensitivity table.

## Exit codes

Same three codes as the rest of the binary (see
`docs/CLI_STEP3.md` for the full table):

| Code | Meaning here |
| --- | --- |
| 0 | `dataset-verify` passed (no gaps, aligned) or `walk-forward` completed |
| 2 | Live trading refused (`live` only; neither command here emits it) |
| 3 | Error: unreadable/unparseable dataset, gaps or misalignment in `dataset-verify`, non-numeric option value, or not enough candles for one fold |

Error messages go to stderr prefixed with `error: `; normal output
goes to stdout as `key=value` lines (or CSV with `--csv`).

## Worked example (offline, from the repo root)

```bash
trading-bot dataset-verify
trading-bot walk-forward
trading-bot walk-forward --csv > folds.csv
trading-bot walk-forward --fee-bps 10 --slippage-bps 5   # the defaults, spelled out
```

No step in this example touches the network, needs a key, or places
an order. If `dataset-verify` does not print `candles=8736`,
`gaps=0`, and `sha256_matches_manifest=true`, stop and fix the
dataset before reading anything into the walk-forward numbers.
