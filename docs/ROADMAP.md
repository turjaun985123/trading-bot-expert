# Trading Bot Expert — Roadmap

Status as of 2026-12-19: Step 2 (foundation) in progress. Nothing in this
repository trades live money. This document records the step sequence, the
owner's market decision, and the gate that closes each step. It is a plan,
not a promise: a step is done only when its gate passes, and the owner
chooses whether the next step starts.

See `docs/CHARTER.md` for the charter this roadmap implements.

## Honest bar

- No accuracy or profit claim is made anywhere in this project, and none
  may be added. A trading bot cannot be guaranteed accurate or profitable.
- The only performance numbers this project may ever publish are measured
  backtest or paper-trading results on named data, with fees, slippage,
  and spread modelled, and with the data range and parameters stated.
- Agent counts, line counts, and module counts are not progress. A step
  moves only when its gate below passes.
- Verification is by GitHub Actions CI on the exact commit
  (`cargo fmt --check`, clippy with `-D warnings`, tests, build on
  Ubuntu, Windows, and macOS). Until CI is green on that commit, the
  work is unverified. Local builds are not proof.

## Owner decision recorded 2026-12-19: crypto first, Binance Spot testnet

At the Step 1 gate the owner chose the first market:

- **Crypto first, via Binance Spot testnet.** The first broker adapter is
  `crates/brokers/binance`, targeting the Binance Spot testnet only.
- **Core stays market-agnostic.** `crates/core` (candles, ticks,
  indicators, strategy signals, broker trait) must not depend on Binance
  types or assumptions. Forex, stocks, or other crypto venues are added
  later as new adapters behind the same broker trait, without rewriting
  the engine. No such adapter is scheduled until the owner names one.
- **Testnet only.** The only default base URL in the adapter is the
  Binance Spot testnet. Live Binance endpoints are unreachable in this
  foundation: there is no live configuration switch, flag, or
  environment variable that enables them.
- **No API keys.** There are no API keys anywhere in this repository —
  not in code, config, tests, fixtures, docs, or commit history — and
  none may be added. Step 2 uses public market-data types only: no
  signed requests, no account endpoints, no order placement. Keys must
  never be pasted into chat, issues, or pull requests either.
- **No live trading.** Enabling live trading is not a configuration
  change. It requires its own future step (Step 9 below) with explicit
  owner approval, a credential design using secure storage outside the
  repository, hard loss limits, and a tested kill switch. Until that
  step is approved and completed, any `live` command must refuse to run.

If any later work conflicts with these rules, the rules win and the work
stops until the owner changes them explicitly.

## Step sequence

Each step ends the same way: report the CI verdict and the measured
result for that step's gate, state what remains unverified, then ask the
owner for the next step. No step starts on its own, and breadth (more
indicators, more strategies, more venues) does not jump ahead of the
core step the owner ordered.

### Step 1 — Charter + market/exchange choice — done

Deliverable: `docs/CHARTER.md` and the market decision recorded above.
Gate: owner picked the first market. Passed 2026-12-19 (crypto first,
Binance Spot testnet).

### Step 2 — Foundation: workspace scaffold + CI + core types + config — in progress

Scope:

- Rust workspace with market-agnostic crates: `core`, `risk`,
  `backtest`, `store`, `cli`, `gui` (state/model shell only; the real
  egui/eframe window is Step 7), and `crates/brokers/binance`
  (testnet market-data types and endpoint configuration, public data
  only).
- Core types and pure logic with unit/property tests: candles, ticks,
  symbols, timeframes, indicators, strategy signals, risk rules
  (position sizing, daily-loss and drawdown guards, kill-switch state),
  backtest metric helpers (fees, slippage, drawdown, expectancy), and
  storage/audit record models.
- CLI shell (`status` / `backtest` / `paper` / `kill` surfaces as
  modelled in this step); `live` is refused.
- CI workflow as described in the honest bar above.
- Documentation: charter, this roadmap, README status.

Explicitly out of scope for Step 2: placing orders anywhere (including
testnet), signed or authenticated requests, API keys, live endpoints,
real SQLite persistence (the `store` crate is a model until its step),
the real GUI window, and any performance claim.

Gate: CI green on the exact commit, and the testnet-only / no-keys /
live-refused rules above hold in the merged tree (default base URL is
the Spot testnet, no key material present, `live` refuses). The owner
then decides whether Step 3 starts.

### Step 3 — Market data + storage + replay fixture

Scope: fetch public Binance Spot testnet market data through the
adapter, persist candles in SQLite via `store`, and replay a recorded
fixture deterministically in tests. Still public data only — no keys,
no signed requests, no orders.

Gate: CI green; a named fixture replays to the same stored candles and
audit records on every run; rate-limit and malformed-response handling
are covered by tests, not assumed.

### Step 4 — Indicators + first strategy + backtester

Scope: wire indicators and one named strategy through an event-driven
backtester over stored/replayed data, modelling fees, slippage, and
spread, with no look-ahead. Report win rate, expectancy, Sharpe, and
max drawdown for the named data range and parameters.

Gate: CI green; backtest report is reproducible from the fixture/data
named in it. Results are reported as measured on that data only — they
are not a forecast and not an accuracy or profit claim.

### Step 5 — Risk engine + paper trading on testnet/feed

Scope: every paper order passes the `risk` crate first (position
sizing, daily-loss limit, drawdown guard, kill switch). Paper trading
runs against the testnet/feed with simulated fills; audit log records
every decision and rejection.

Gate: CI green; risk rejections and kill-switch behaviour demonstrated
in tests and in a paper run; no real order reaches any venue. If
testnet order placement is ever wanted, it needs explicit owner
approval and a key-handling design first — it is not implied by this
step.

### Step 6 — CLI complete

Scope: the CLI drives the same engine as every other front end —
backtest, paper, status, and kill as working commands with config via
file and flags. `live` continues to refuse.

Gate: CI green; each command exercised end to end against fixture/
testnet data; exit codes and error messages covered by tests.

### Step 7 — GUI complete

Scope: the egui/eframe window over the same core engine as the CLI —
chart and indicators, positions, P&L, risk panel, strategy controls,
backtest results. No duplicated trading logic in the GUI crate.

Gate: CI green on all platforms; the owner's own run of the GUI is the
final verdict on look and behaviour — green CI does not replace it.

### Step 8 — Walk-forward validation + paper-trading soak

Scope: walk-forward splits (train/validate separation, no tuning on the
validation window) and a paper-trading soak period of a length the
owner sets, with the audit log reviewed for risk-limit breaches,
missed fills, and data gaps.

Gate: measured walk-forward and soak results reported with data,
parameters, fees, and slippage stated, including losing periods.
Whatever the numbers are, they are reported as measured; they do not
become a profit or accuracy guarantee.

### Step 9 — Live readiness review (only if the owner orders it)

This step does not exist until the owner explicitly approves it. It is
a review before it is any code: credential storage outside the
repository, smallest-size limits, hard daily-loss and drawdown caps,
kill switch tested end to end, and a written list of what could still
lose money. Live endpoints stay unreachable until this review passes
and the owner approves enabling them.

Gate: owner approval after the review. Without it, the project remains
testnet/paper only, which is a valid end state.

## Rules that apply to every step

1. Testnet only, no API keys in the repository, no live trading —
   until and unless Step 9 changes that with explicit owner approval.
2. Core stays market-agnostic; venue specifics live only in
   `crates/brokers/<name>` adapters.
3. Every order path (paper now, anything later) passes the risk engine
   before execution; the kill switch must always be able to stop it.
4. Money is decimal, not float, wherever amounts are represented.
5. CI is the only verification judge; report every CI verdict, pass or
   fail, and say "unverified" until CI is green on the exact commit.
6. One step at a time, in the order above, each closing at its gate
   with the next step brought to the owner. Sequencing the owner names
   overrides this document, and this document is then updated to match.
