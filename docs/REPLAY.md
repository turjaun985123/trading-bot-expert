# Deterministic Replay

How Trading Bot Expert replays candles so that a signal, and the fill
attributed to it, mean exactly what the report says they mean — no
look-ahead, no hidden randomness, no invented prices.

Status: Step 3. Owner gate: **BTCUSDT, 15m timeframe, MA crossover
(fast 9 / slow 21)** as the first strategy. Market data is Binance Spot
**testnet only** (`testnet.binance.vision`); replay itself reads a local
fixture or stored candles and touches no network at all. **No API keys,
no orders, live endpoints refused.** Enabling live trading requires a
future explicit approval step by the owner; nothing in this document is
that approval.

The committed fixture (`parity/btcusdt_15m_fixture.json`) is **synthetic,
testnet-shaped data, labelled as such** — a live fetch from the build VM
returned HTTP 451, and CI must never depend on live network. Replay over
that fixture proves plumbing and determinism only. It is not recorded
market data, and no result over it is evidence about BTCUSDT behaviour,
strategy quality, accuracy, or profit. No such claim is made anywhere in
this project without measured results on named data, with costs modelled
(see `docs/BACKTEST_HONESTY.md`).

## The three rules everything else follows from

1. **Closed candles only.** A signal may use a candle's close (and its
   high/low/volume) only after that candle has closed. During the candle,
   its final close does not exist yet.
2. **Next-open fills.** A signal produced at the close of bar *i* fills
   no earlier than the open of bar *i+1*. It never fills at bar *i*'s
   close — that price was only learned at the moment the signal was
   computed, so filling there assumes trading at a price from the past.
3. **Same input, same output.** The same candle sequence, the same
   parameters, and the same code version produce the same signals and
   fills, in the same order, on every run. Replay reads no wall clock,
   no randomness, no network, and no environment state that can change
   the result.

A quick self-test for any replay feature: "Could a trader sitting at
that timestamp, with only the feed received up to that moment, have
computed exactly this?" If not, it does not go in.

## Inputs and identity of a run

A replay run is fully described by:

- the candle sequence: symbol (`BTCUSDT`), timeframe (`15m`), bar count,
  first and last `open_time_ms` (milliseconds since the Unix epoch, UTC;
  15m bars open at `:00`, `:15`, `:30`, `:45`), and where the candles came
  from (fixture path or store query), including the synthetic-fixture
  label when it applies;
- the strategy parameters: fast period 9, slow period 21 unless the run
  explicitly overrides them, in which case the report states the values
  used;
- the fill-cost parameters, when fills are priced: slippage in basis
  points and the fee schedule (see "Fill pricing" below). A run with
  zero fees and zero slippage must say so next to any return figure;
- the code version (commit) that produced the output.

If any of those differ, it is a different run and its numbers are not
comparable without saying so. Fixtures and reports contain no API keys,
account identifiers, or private account data — replay needs none.

### Input validation happens before replay

The replay cursor (`crates/backtest`, `bt_replay_cursor`) consumes a
fixed sequence exactly once per pass, in order. It never reorders,
repeats, or skips candles on its own, and `reset` rewinds it so the same
sequence replays identically. That contract only holds if the sequence
handed to it is already sane, so validation is a separate, earlier step:

- candles are in strictly ascending `open_time_ms` order; duplicates and
  out-of-order bars are rejected or removed **before** replay, and the
  count removed is reported — never silently absorbed by the cursor;
- every candle is well-formed: all fields finite, volume non-negative,
  `high >= max(open, close)` and `low <= min(open, close)`;
- gaps are detected and reported. A missing 15m bar means the next
  candle in the sequence is not the next 15m open in time. A fill priced
  at that later open must show its actual `fill_open_time_ms` in the
  report; it must not be described as a contiguous next-open fill.
  Candles are never fabricated to fill a gap.

Malformed input produces an error or a reported exclusion, never a
panic and never a quietly different result.

## The event loop, bar by bar

For each bar *i* in sequence, in this exact order:

1. **Fill pending signals at this bar's open.** If the close of bar
   *i-1* produced a signal, it is priced now, at bar *i*'s open (plus
   adverse slippage, below). The decision to trade was made at the
   previous close; nothing about bar *i* — not its high, low, close, or
   volume — may change, resize, or cancel that decision in this model.
   The engine may read bar *i*'s open to price the fill, but it must not
   pass bar *i*'s other fields to the strategy before the bar closes.
   (The cursor's `peek` exists for the engine; strategy code that peeks
   at the next candle is look-ahead, however convenient.)
2. **Close the bar.** Only now are bar *i*'s close, high, low, and
   volume added to the strategy's history.
3. **Evaluate the strategy on closed history only.** Indicators are
   computed from closes up to and including bar *i*, nothing later.
4. **Queue any signal for the next open.** A signal from bar *i*'s close
   becomes pending; the earliest it can fill is bar *i+1*'s open, in
   step 1 of the next iteration.

The no-look-ahead guard (`bt_no_lookahead`) enforces the same rule on
recorded signal/fill pairs after the fact: fill bar must be at least
signal bar + 1 (a configured minimum delay below one bar is clamped to
one), fill open time must be strictly after the signal bar's open time,
and fills must be ordered by fill bar. A same-bar fill is a violation,
not a modelling choice.

### End of data

A signal on the **last** bar has no next open. It is reported as
pending/unfilled — not dropped silently, and never filled at the last
close or at an invented price. Likewise, an open position at the end of
the sequence is reported as open (marked, if at all, at the last close
and labelled as an unrealised mark), not as a closed trade.

## Closed-candle signals: MA crossover 9/21

The Step 3 strategy is a simple-moving-average crossover on closes
(`crates/core`, `strat_ma_cross_events`):

- `fast_ma[i]` is the mean of closes `i-8 ..= i`; `slow_ma[i]` is the
  mean of closes `i-20 ..= i`. Both use only closed bars.
- **Warm-up is real.** The slow average first exists at index 20 (the
  21st closed bar). A crossover needs both averages on two consecutive
  bars, so the earliest possible signal is at index 21 (the 22nd closed
  bar). Warm-up bars produce no signals, and reports state how many bars
  were consumed by warm-up. Seeding an average with future data to skip
  warm-up is look-ahead.
- **Bullish crossover at bar *i*:** fast was at or below slow at *i-1*
  (`fast_ma[i-1] - slow_ma[i-1] <= 0`) and is strictly above slow at *i*
  (spread `> 0`). **Bearish** is the mirror image: spread `>= 0` at
  *i-1`, strictly `< 0` at *i*. The equality cases are part of the
  definition: touching zero is not crossing, and the same input always
  resolves ties the same way.
- A bar where either average is undefined (warm-up) or any close in an
  averaging window is non-finite produces no event.
- No crossover means no signal and no fill. The strategy does not
  re-signal merely because fast remains above slow; it signals on the
  crossing bar only.

A signal is a direction (buy/sell) pinned to the bar whose close
produced it. Position sizing, whether a sell with no open position is a
no-op or something else, and risk limits belong to the ledger and risk
layers, not to signal generation — but whatever those layers decide must
be explicit in the report. A sell must never silently become a short
position, and a signal the risk layer rejects must be reported as
rejected, not erased.

## Fill pricing: next open, adverse slippage, fees on both legs

Fill pricing (`bt_fill_next_open`) is separate from signal generation:

- Reference price is the **open of bar *i+1***, where *i* is the signal
  bar. The fill record carries both indices and the fill bar's
  `open_time_ms`, so every fill can be audited against its source candle.
- Slippage moves the price **against** the trader by a configured number
  of basis points (1 bp = 0.01%): a buy fills at
  `open * (1 + bps / 10_000)`, a sell at `open * (1 - bps / 10_000)`.
  The bps value is an input stated in the report, not a hidden constant;
  invalid values (non-finite, negative, above 100%) are errors, and a
  slippage that would leave a non-positive fill price is an error, not
  a clamped price.
- Fees are charged on **both** legs of a round trip, on notional, at the
  stated maker/taker assumption (taker when uncertain), and total fees
  paid are reported as their own line. See `docs/BACKTEST_HONESTY.md`
  for the full cost rules; replay does not weaken them.
- A missing next candle, an out-of-range signal index, or a non-finite /
  non-positive next open is a reported error (`FillError`), never a
  fallback to the signal bar's close.

What next-open pricing does **not** model, and reports must not imply it
does: intrabar price path, bid/ask spread beyond the slippage parameter,
order-book depth, partial fills, latency between close and order
arrival, exchange tick/step/min-notional filters, or testnet-versus-live
liquidity differences. It is a deliberately simple, honest convention —
the first price that exists after the signal could have been computed —
not a simulation of an exchange. No orders are placed by replay, on
testnet or anywhere else.

## Why it is deterministic

- **Pure core.** Cursor, crossover, no-look-ahead guard, and fill pricing
  are pure logic: no I/O, no network, no clock, no randomness, no
  credentials. Fetching (testnet only, public klines, no keys) and
  storage happen outside replay; replay consumes the resulting sequence.
- **Fixed order of operations.** Candles are consumed in sequence order;
  moving averages sum their window in bar order; signals and fills are
  emitted in bar order. No hash-map iteration, parallelism, or
  completion-order effect may influence output order or arithmetic.
  Floating-point results are therefore reproducible for the same input
  and code; output formatting uses fixed precision so reports diff
  cleanly between runs.
- **Reset means identical.** Rewinding the cursor and replaying the same
  sequence with the same parameters yields the same signals and fills.
  A second pass that differs is a bug, not a new sample.
- **CI is the judge.** Replay tests run in GitHub Actions on the
  committed synthetic fixture — no live network, no keys — on Ubuntu,
  Windows, and macOS. A result produced by code that has not passed CI
  on that exact commit is unverified and labelled so. No local build is
  proof of anything.

### Invariants tests must pin down

- **Prefix invariance (the look-ahead test):** appending more bars to
  the sequence never changes signals or fills already produced for
  earlier bars. If it does, something read the future.
- **Rerun identity:** two runs over the same fixture and parameters
  produce identical signal/fill lists; reset-and-replay does too.
- **Warm-up:** no signal before index 21 with 9/21 periods; a series too
  short for two consecutive defined averages produces no events.
- **Tie handling:** spread exactly `0` on the previous bar followed by a
  strict sign is a crossover; spread staying at `0` is not.
- **Next-open only:** every fill's bar index is signal index + 1 (or
  later under a configured delay), its reference price is that bar's
  open, and slippage is adverse on both sides.
- **Last-bar signal** is pending/unfilled; **empty and short series**
  are valid inputs that produce no signals and no panic.
- **Bad input is reported:** duplicate/out-of-order bars, gaps, and
  malformed candles surface as errors or counted exclusions, never as
  silently different numbers.

## Reading a replay report

Minimum contents, every time: symbol and timeframe; candle source with
the synthetic-fixture label when it applies; bar count, first/last open
times, gaps and exclusions; warm-up bars; fast/slow periods; slippage
bps and fee assumptions (or an explicit zero-cost label); each signal
with its bar index and open time; each fill with signal index, fill
index, fill open time, reference open, slippage, fill price, and fee;
pending/unfilled signals and any open position at the end; code version.

And the standing caveat, in the report and not just here: a replay over
synthetic or testnet-shaped data demonstrates that the machinery is
deterministic and look-ahead-free. It says nothing about whether the
9/21 crossover on BTCUSDT 15m makes money. That question needs named
real data, modelled costs, out-of-sample validation, and paper trading
first — in that order, with the owner's approval before anything live.
