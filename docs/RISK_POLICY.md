# Risk Policy — Trading Bot Expert

Status: Step 2 foundation policy. This document states the rules the risk
engine must enforce. It does not claim those rules are fully wired into a
trading path yet, and it makes no claim about profit, accuracy, or win rate.
A limit existing in this document is not evidence that a strategy is safe or
profitable.

## 1. Scope: testnet only, no keys, no live trading

- The first market is crypto, through **Binance Spot testnet only**.
- **No API keys** are required, accepted, or stored in this step. Keys must
  never be committed to the repository, pasted into chat, or embedded in
  code, config examples, tests, or logs.
- Live Binance endpoints and live order placement are out of scope and must
  stay unreachable. Enabling live trading is a separate future step that
  requires the owner's explicit approval, a live-readiness review, and
  credentials held in secure storage — none of which this policy grants.
- Testnet balances and fills are simulated. Testnet results must never be
  reported as live performance or as evidence of future profit.
- The core and risk crates stay market-agnostic: limits are expressed in
  account currency, fractions of equity, and counts, not in
  Binance-specific terms. Exchange-specific rules (tick size, lot size,
  minimum notional) belong in the broker adapter and are checked in
  addition to, never instead of, these limits.

## 2. Principles

1. **Fail closed.** If equity, position state, market data, or a limit value
   is missing, stale, unparsable, or inconsistent, the order is rejected.
   "Unknown" is never treated as "zero risk".
2. **Every order passes risk before execution.** No strategy, CLI flag, or
   GUI action may bypass the risk check. There is no "force" override.
3. **Decimal money, never float money.** Balances, sizes, prices, and loss
   accounting use decimal arithmetic so limit comparisons are exact.
4. **Limits only tighten automatically.** The engine may reduce allowed
   size or halt trading on its own. It must never raise a limit, reset a
   loss counter, or re-arm a tripped kill switch without the operator
   procedure in §6.
5. **The kill switch outranks the strategy.** A halted state blocks new
   orders regardless of signal strength.
6. **Everything is audited.** Every risk decision — allow, reject, trip,
   reset — is recorded with timestamp, limit values in force, and reason,
   so a halt can be reconstructed after the fact.

## 3. Loss and exposure limits

All limits below are mandatory checks. A proposed order that would breach
any one of them is rejected in full; the engine does not silently shrink an
order to fit unless position sizing (§4) produced that size in the first
place.

| Limit | Rule |
| --- | --- |
| Per-trade risk | Planned loss at the stop price (size × distance to stop, plus estimated fees and slippage) must not exceed the configured fraction of equity. A trade without a defined stop is rejected. |
| Max position size | No single position may exceed the configured maximum, in both notional value and fraction of equity; the stricter bound wins. |
| Total exposure | The sum of open position notionals must not exceed the configured exposure cap. Correlated positions count at full value; no netting credit is assumed. |
| Daily loss limit | When realised plus unrealised loss for the trading day reaches the configured limit, no new orders are accepted for the rest of that day and the kill switch trips (`daily_loss_limit`). |
| Max drawdown | When equity falls by the configured fraction from its recorded peak, trading halts and the kill switch trips (`max_drawdown`). This is measured on equity, not on a single strategy's P&L. |
| Consecutive losses | After the configured number of consecutive losing trades, trading pauses for a cooldown (§6) and the kill switch trips (`consecutive_losses`). |
| Leverage | Spot only: leverage is fixed at 1×. Margin, futures, borrowing, and short selling are not supported and must not be emulated by oversizing. |
| Order sanity | Zero, negative, or non-finite sizes and prices are rejected. Orders below the venue minimum notional or off the venue tick/lot grid are rejected by the adapter, not rounded into validity by the risk engine. |

Configuration rules:

- Every limit must be present and positive in config. A missing, zero, or
  negative limit is a startup error, not a default of "unlimited".
- There is no configuration value that disables a limit. To trade smaller,
  set a smaller limit; to stop trading, use the kill switch.
- Loosening a limit takes effect only on restart, after the new config is
  validated and logged. Tightening a limit may take effect immediately.
- Daily loss accounting uses a single, explicit day boundary (UTC) recorded
  in config, so "today's loss" cannot drift with the host timezone.
- Fees and slippage estimates are included in loss accounting. A backtest
  or paper run that ignores them overstates results and must not be used
  to justify loosening any limit.

## 4. Position sizing

- Size is derived from per-trade risk and stop distance, then capped by
  max position size and remaining exposure headroom. The smallest result
  wins.
- If the computed size falls below the venue minimum, the trade is skipped.
  Size is never rounded up past a limit to meet a minimum.
- Adding to a losing position (averaging down) is treated as a new order:
  it must pass every check again, including the combined position cap and
  the combined planned loss at the stop.

## 5. Kill switch

### 5.1 States

Trading is allowed **only** in the `armed` state. Every other state blocks
new orders:

- `armed` — normal operation; all §3 checks still apply to every order.
- `tripped` — a trigger fired; new orders blocked, awaiting operator
  acknowledgement.
- `acknowledged` — operator has seen the trip; still blocked.
- `cooling_down` — mandatory waiting period before reset is possible;
  still blocked.
- `latched` — repeated trips exhausted the trip budget; blocked until the
  full reset procedure in §6 is completed.
- `disabled` — trading deliberately switched off by the operator; blocked.

### 5.2 Triggers

The kill switch trips, with the reason recorded, on any of:

- `manual` — the operator pressed it (CLI or GUI). Manual trip must always
  be available, must not require confirmation dialogs that delay it, and
  must work even if market data is down.
- `daily_loss_limit` — §3 daily loss limit reached.
- `max_drawdown` — §3 drawdown limit reached.
- `consecutive_losses` — §3 consecutive-loss limit reached.
- `position_limit_breach` — observed position state exceeds a cap, which
  indicates a bug or an external fill; halt first, investigate second.
- `connectivity_loss` — the feed or venue connection is lost beyond the
  configured tolerance.
- `data_staleness` — market data is older than the configured maximum age.
  Trading on stale prices is prohibited.
- `order_reject_storm` — the venue rejects orders repeatedly, indicating
  invalid state, bad filters, or a venue-side problem.

### 5.3 What tripping does and does not do

- Tripping **blocks new orders immediately** in the engine, before any
  network call is attempted.
- Where an adapter is connected, tripping requests cancellation of open
  orders on a best-effort basis. Cancellation is not guaranteed: an order
  may already have filled, and a disconnected venue cannot confirm
  anything. The audit log must record what was requested and what was
  confirmed, separately.
- Tripping does **not** by itself close open positions. Automatic
  liquidation is a separate, explicit operator decision, because a forced
  market exit can realise a worse loss than holding. On testnet this is
  simulated either way; the distinction matters before any future live
  step and must be settled there, in writing.
- A trip is never cleared by restarting the process. Halted state and trip
  history persist across restarts; a fresh start with a tripped or latched
  switch starts halted.

### 5.4 Trip budget and latching

Repeated trips in a short window indicate the underlying cause is not
fixed. After the configured number of trips (default budget: 3) the switch
**latches**: cooldown alone no longer permits reset, and §6's full
procedure is required. The budget counter is not reset by restarting.

## 6. Cooldown and reset procedure

Resetting is an operator action, never automatic. Auto-reset is disabled by
default and must stay disabled for loss-related trips
(`daily_loss_limit`, `max_drawdown`, `consecutive_losses`,
`position_limit_breach`).

To return to `armed`, all of the following must hold, in order:

1. The trip reason is identified from the audit log. "Unknown" is not an
   acceptable diagnosis for a loss-related trip; if the cause cannot be
   found, the switch stays latched.
2. The cooldown period configured for that reason has fully elapsed.
   Cooldowns are measured on a monotonic clock; wall-clock changes must not
   shorten them.
3. The condition that tripped the switch no longer holds (for example,
   data is fresh again, connectivity is restored, or a new trading day has
   begun for a daily-loss trip — a daily-loss trip is never reset on the
   same day).
4. Position and equity state are reconciled against the venue (testnet)
   before re-arming, so limits are computed from real state, not from
   memory of state before the halt.
5. The operator explicitly acknowledges and resets, and the reset — who,
   when, trip reason, diagnosis — is written to the audit log.

## 7. Backtest and paper trading

- The same risk engine and the same limits apply in backtest, paper, and
  testnet modes. A strategy that only "works" with risk checks disabled
  does not work.
- Backtests must model fees, slippage, and spread, and must not use
  look-ahead data. Results are reported with max drawdown and the number
  of risk rejections and kill-switch trips, not just return.
- Paper/testnet soak results are reported as measured, on named data and
  dates. They are not a promise of live results.

## 8. Verification

- Risk rules are verified by automated tests in CI (GitHub Actions is the
  judge; local runs are not proof). Each limit and each kill-switch
  transition needs a test that shows the order blocked or the state
  changed, including boundary values (exactly at the limit, one unit
  beyond it).
- A change that weakens a check to make a test pass is prohibited. Fix the
  code or fix the test's expectation with a written justification in the
  commit; never delete the guard.
- Before any future live step, the kill switch must be exercised end to
  end — manual trip, automatic trip, latch, cooldown, reset — on testnet,
  with the audit log reviewed by the owner. That rehearsal is a gate, not
  a formality.

## 9. Changing this policy

- Limit values live in config; the rules in this document change only by
  editing this file in a reviewed commit that states what changed and why.
- No change may introduce live trading, API-key handling, leverage, or a
  bypass around the risk engine. Those each require their own explicit
  owner decision recorded in the charter, not a quiet policy edit.
