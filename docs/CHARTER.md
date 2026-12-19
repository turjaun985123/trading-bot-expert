# Trading Bot Expert — Step 1 Charter (prepared 2026-12-19)

Status: Step 1 prepared. Market/exchange choice is the user's gate before any
100-agent implementation wave launches. Nothing here trades live money.

## Honest bar

No trading bot is "perfect" or guaranteed accurate/profitable. What we can
build and prove: correct execution, strict risk limits, honest backtests
(fees + slippage + walk-forward, no look-ahead), paper trading first, and a
kill switch. Accuracy claims only ever come from measured backtest/paper
results on named data — never from agent or line counts.

## Shape (Rust, one workspace)

- `core` — market-agnostic engine: candles/ticks, indicators, strategy trait,
  signals, position/order state machine, decimal money (no float money)
- `risk` — position sizing, max drawdown, daily loss limit, kill switch,
  leverage cap; every order passes risk before execution
- `backtest` — event-driven replay, fees/slippage/spread modelled,
  walk-forward splits, report (win rate, expectancy, Sharpe, max DD)
- `brokers/<name>` — one adapter per exchange/broker behind one trait;
  testnet/paper first, live only behind explicit user approval + API keys
  in secure storage, never in code or chat
- `cli` — `bot backtest`, `bot paper`, `bot live` (guarded), `bot status`,
  `bot kill`, config via file + flags
- `gui` — native Rust GUI (egui recommended: single binary, no web stack):
  chart + indicators, positions, P&L, risk panel, strategy controls,
  backtest results; same core engine as CLI, no duplicated logic
- `store` — SQLite: candles, trades, signals, audit log of every decision

## 100-agent wave shape (per step, sequenced — core before breadth)

10 squads x 10 agents, each squad owns one slice and integrates into the
same tree; a step closes only when its gate passes (CI green on the exact
commit + measured result), then the next step is brought to the user.

1. Market data / feed correctness
2. Indicators & strategy signals
3. Risk engine
4. Execution / broker adapter
5. Backtester & metrics honesty
6. CLI
7. GUI
8. Storage & audit log
9. Tests (unit, property, replay fixtures)
10. Security, config, docs

Lesson carried from Pirbaba: 100 agents producing docs/modules is not
progress. Each wave must move a named gate; analysis integrates as it
arrives; no breadth wave ahead of the core step the user ordered.

## Step sequence (each step ends with asking the user for the next)

1. Charter + market/exchange choice (this step)
2. Workspace scaffold + CI + core types + config (no trading)
3. Market data + storage + replay fixture
4. Indicators + first strategy + backtester with fees/slippage
5. Risk engine + paper trading on testnet/feed
6. CLI complete
7. GUI complete (same engine)
8. Walk-forward validation + paper-trading soak period
9. Live readiness review — only with user's explicit approval, small size,
   hard loss limits, kill switch tested

## Verification law

No local builds/tests as proof; GitHub Actions CI is the judge (standing
workspace law; Pirbaba's local-only exception does not transfer). Report
every CI verdict. "Unverified" until CI is green on the exact commit.

## Gate decision recorded 2026-12-19

Owner chose: crypto first — Binance Spot testnet, adapters for other
markets later. Live endpoints stay unreachable without a future explicit
approval step. No API keys in the repo.
