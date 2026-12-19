# Market Data — Binance Spot Testnet Klines

This document describes how Trading Bot Expert obtains, validates, and
stores candle (kline) data in Step 3. It is a design and behaviour
record, not a promise about any future step.

## 1. Scope: testnet only, no keys, no orders

Step 3 is fixed by owner gate (2026-12-19) to one market, one symbol,
one timeframe, and one first strategy:

| Item | Step 3 value |
| --- | --- |
| Venue | Binance Spot **testnet only** |
| Base URL | `https://testnet.binance.vision` |
| Symbol | `BTCUSDT` |
| Timeframe | `15m` (900,000 ms per candle) |
| First strategy | MA crossover, fast 9 / slow 21 |
| API keys | **None.** No key, secret, or signed request exists in this step |
| Orders | **None.** This step reads public market data only |
| Live endpoints | Unreachable. There is no live base-URL constant to select, and `live` is refused |

Public klines need no authentication, so Step 3 needs no credential of
any kind. Nothing in this design should be read as a step toward live
trading: enabling live endpoints, signed requests, or order placement
each require a future explicit owner approval step, recorded the same
way the testnet decision was recorded in `docs/CHARTER.md`.

No accuracy or profit claim is made anywhere in this document. Market
data plumbing says nothing about whether a strategy works; that can
only ever come from measured backtest and paper results on named data,
with fees and slippage modelled (see `docs/BACKTEST_HONESTY.md`).

## 2. The klines request

The only market-data endpoint Step 3 uses is the public klines
endpoint on the Spot testnet:

```text
GET https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=500
```

Request parameters:

| Parameter | Step 3 value | Notes |
| --- | --- | --- |
| `symbol` | `BTCUSDT` | Owner-gated default. Validated as ASCII alphanumeric before any URL is built |
| `interval` | `15m` | Owner-gated default. Interval strings are case-sensitive (`1m` is one minute, `1M` is one month) |
| `limit` | `500` default, `1..=1000` accepted | 1000 is the endpoint's per-request ceiling; longer histories are paged, never requested in one oversized call |
| `startTime` / `endTime` | Optional, ms since Unix epoch (UTC) | Used by the pagination planner to walk a range in windows of at most `limit` candles |

Rules that hold for every request this program builds:

- The host is exactly `testnet.binance.vision` over HTTPS. Look-alike
  hosts (the testnet name as a subdomain of another domain, a trailing
  dot, an explicit port, userinfo, plain HTTP) are rejected, not
  normalised into acceptance.
- No `X-MBX-APIKEY` header, no signature, no timestamp/recvWindow
  signing parameters — there is nothing to sign with and no account
  endpoint is ever called.
- Parameters are validated before a URL exists. An invalid symbol,
  interval, or limit is an error at argument-parsing time, not a
  malformed request sent to the venue.

The CLI `fetch` command exposes this as
`fetch [--symbol BTCUSDT] [--interval 15m] [--limit 500] [--out PATH]`.
Because the workspace carries zero external crates, HTTPS transport is
delegated to the system `curl` binary. If `curl` is missing, `fetch`
fails with an explicit message saying so; the offline paths (fixture,
replay, backtest summary) do not need `curl` or the network at all.

## 3. The klines response

The endpoint returns a JSON array of arrays. Each inner array is one
candle with twelve fields, mixing integers and decimal strings:

```text
[1766016000000, "87000.00", "87035.00", "86605.00", "86640.00",
 "12.50000", 1766016899999, "1083000.00", 120, "6.87500",
 "595650.00", "0"]
```

| Index | Field | Type | Used in Step 3 |
| --- | --- | --- | --- |
| 0 | Open time (ms since epoch, UTC) | integer | Yes — candle identity and ordering |
| 1 | Open price | decimal string | Yes |
| 2 | High price | decimal string | Yes |
| 3 | Low price | decimal string | Yes |
| 4 | Close price | decimal string | Yes — MA crossover input |
| 5 | Base asset volume | decimal string | Yes |
| 6 | Close time (ms since epoch, UTC) | integer | Yes — sanity-checked |
| 7 | Quote asset volume | decimal string | Parsed, not yet used by the strategy |
| 8 | Number of trades | integer | Parsed, not yet used by the strategy |
| 9 | Taker buy base asset volume | decimal string | Parsed, not yet used by the strategy |
| 10 | Taker buy quote asset volume | decimal string | Parsed, not yet used by the strategy |
| 11 | Ignore (unused by Binance) | any | Skipped |

Facts the rest of the system relies on:

- Times are milliseconds since the Unix epoch in UTC. A `15m` candle
  opens on the 900,000 ms grid and its close time is
  `open_time + 899,999`.
- Prices and volumes arrive as decimal **strings**. They are parsed
  deliberately, never trusted as floats straight off the wire, and
  non-finite or negative values are rejected during validation.
- Rows with at least eleven fields are accepted (the trailing
  "ignore" field is optional) and extra trailing fields are skipped,
  so a venue-side addition does not break parsing. Short or malformed
  rows produce a named error, never a panic and never a silently
  invented candle.
- The most recent candle in a live response is normally still
  **in progress**: its close price and volume keep changing until the
  interval ends. It must not be treated as a closed candle by the
  strategy or the backtest. Signals are computed on closed candles
  only; acting on the in-progress candle would be a form of
  look-ahead that flatters results.

## 4. From wire to store: validation before trust

Fetched or fixture data passes the same gauntlet before anything
downstream (store, replay, MA crossover) may use it:

1. **Parse.** The hand-rolled klines JSON parser turns the payload
   into rows of string fields, rejecting empty input, trailing data,
   and nested structures where scalars belong.
2. **Decode.** Each row is decoded field by field against the table
   in section 3.
3. **Sanity-check.** Prices must be finite and positive, volume
   finite and non-negative, high/low must bracket open/close, open
   times must sit on the 15-minute grid, and close time must match
   the interval. Failures are reported as a list of named issues so
   bad rows can be counted and rejected, not silently repaired.
4. **Order and de-duplicate.** Candles are sorted by open time and
   duplicates (same open time fetched twice, e.g. across paginated
   windows) collapse to one.
5. **Gap-detect.** Missing open times between consecutive candles
   are reported as explicit gap ranges. A gap is surfaced, never
   papered over with fabricated candles: a backtest over data with a
   hole must say so.

Only then do candles reach the persistent candle store and the
deterministic replay. Replay and backtest consume stored candles;
they never fetch.

## 5. Pagination

One request returns at most 1000 candles (about 10.4 days at `15m`;
the 500 default is about 5.2 days). Longer histories are split by a
pure pagination planner into half-open windows `[start_ms, end_ms)`
that tile without gaps or overlaps, each covering at most `limit`
candle open times, converted to the endpoint's inclusive `endTime`
only at request-build time. The planner also provides a cursor so a
partially received batch can be resumed instead of restarted. A
safety cap on planned windows stops a typo'd range from allocating
forever.

## 6. Rate limits

Binance meters REST traffic by **request weight** per rolling minute
(plus raw-request and order budgets, which Step 3 does not consume —
there are no orders). Responses report usage in
`X-MBX-USED-WEIGHT-1M`-style headers. HTTP `429` means slow down;
HTTP `418` means the IP has been temporarily auto-banned after
repeated `429`s, and retrying early only extends the ban.

How Step 3 stays inside the budget:

- **Conservative local budget.** The weight tracker defaults to a
  60-second window with a 1,200 weight cap and 100 weight held in
  reserve for non-polling requests. These defaults are deliberately
  modest and configurable; they are a self-imposed ceiling, not a
  claim about the venue's exact current testnet limits, which the
  venue may change and which this project has not verified against a
  live response (see section 7).
- **Weight is estimated before polling.** Klines weight scales with
  page size in the estimator (limit ≤ 100 → 1, ≤ 500 → 2, ≤ 1000 → 5).
  A caller asks the tracker whether a request fits before sending it,
  and records usage after. Observed `X-MBX-USED-WEIGHT-*` totals, when
  present, only ever raise the local estimate — the tracker never
  talks itself into believing it has more budget than the venue
  reported.
- **Polling cadence is candle-bound.** A `15m` strategy gains nothing
  from polling faster than candles close. Even one fetch per minute
  at the default limit costs roughly 2 weight/minute against the
  1,200 cap — the budget exists to catch runaway loops and
  pagination bursts, not to ration normal use.
- **Backoff honours the venue.** On `429`, a `Retry-After` value is a
  floor: the next attempt never waits less than it. On `418`, a
  configurable ban floor (default 60 s) applies even without
  `Retry-After`. Other retryable statuses (`408`, `425`, `500`,
  `502`, `503`, `504`) and transport failures use deterministic
  exponential backoff (default base 500 ms, doubling, capped at
  30 s, seeded jitter so CI and replays reproduce the same sequence,
  at most 5 attempts). A `Retry-After` longer than the configured
  maximum wait (default one hour) gives up rather than retrying
  early. Success and other client errors are not retried.

## 7. HTTP 451 and the synthetic fixture (honest status)

A live fetch from the build VM to `testnet.binance.vision` returned
**HTTP 451** (Unavailable For Legal Reasons): the endpoint refused to
serve that request from that network. Consequences, stated plainly:

- **451 is not retried.** It is a refusal, not a transient failure;
  retrying the identical request would fail identically. The CLI
  reports it with a dedicated hint instead of a generic HTTP error.
  It is also not routed around: no proxy, mirror, or alternate host
  is used to evade the refusal, and the live endpoint is never
  substituted for the testnet.
- **CI never depends on live network.** The Step 3 test and parity
  data is `parity/btcusdt_15m_fixture.json`: 120 candles in exact
  Binance klines JSON shape, **synthetic and labelled as such**,
  generated 2026-12-19. It is not recorded market data, and no
  result computed over it says anything about BTCUSDT's actual price
  history or about strategy performance.
- **What is therefore unverified:** that a fetch from a network the
  testnet serves returns the shape documented here, the venue's
  current testnet rate-limit numbers, and real response headers. The
  parser, validation, pagination, and budget logic are verified
  offline against the fixture and unit/property tests in CI; the
  live round-trip is verified only when someone runs `fetch` from a
  network where the testnet answers, and that result should be
  recorded when it happens.

When a real testnet fetch does succeed, its output is still testnet
data: prices there track a test environment, not the live market,
and any number derived from it must be reported as testnet-measured,
on named data, with fees and slippage modelled — never as live
performance.

## 8. What this design deliberately does not do

- **No WebSocket stream.** Step 3 is REST polling/fetch only. A
  streaming feed is a later, separately approved step (the Pirbaba
  variant's missing WebSocket support is logged as P1 in
  `docs/PIRBABA_PROBLEMS.md`).
- **No order book, trades, or ticker endpoints** in the Step 3 path,
  even though weight estimators for some exist. Klines are the only
  data the MA crossover consumes.
- **No keys, no account data, no orders** — repeated because it is
  the load-bearing constraint: this layer cannot place, cancel, or
  even query an order, on testnet or anywhere else.
- **No silent data repair.** Gaps, duplicates, and malformed rows
  are reported and handled explicitly (section 4); missing candles
  are never interpolated into existence.
- **No live fallback.** If the testnet refuses or is unreachable,
  the program says so and stops. It never falls back to a live
  endpoint "just for data".
