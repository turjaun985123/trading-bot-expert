# Fixture Provenance

Where the Step 3 candle fixture came from, why it is synthetic, and how it
must be labelled wherever it is used.

## The short version

`parity/btcusdt_15m_fixture.json` is **synthetic, testnet-shaped data**. It
was generated locally on 2026-12-19. It is not recorded market data, it was
not downloaded from Binance, and no candle in it describes a trade that
happened. Its shape copies the Binance Spot klines response so the parser,
candle store, replay, backtest summary, and Rust/Pirbaba parity check can be
exercised offline against the exact format the testnet endpoint returns.

Step 3 scope stays fixed regardless of the fixture: BTCUSDT, 15m timeframe,
MA crossover (fast 9 / slow 21), Binance Spot **testnet only**
(`testnet.binance.vision`), **no API keys, no orders**, and live endpoints
refused. The fixture changes none of that; it only stands in for testnet
market data in tests and CI.

## Why synthetic instead of a recorded testnet capture

Two independent reasons, either of which would be enough:

1. **The live fetch failed.** A fetch from the build VM to
   `testnet.binance.vision` returned HTTP 451. There was no recorded
   testnet response available to commit, and inventing one while calling
   it recorded would have been falsification.
2. **CI must not depend on live network.** A test suite that fetches
   candles at run time fails when the network, DNS, or the venue is down,
   and its expected output changes whenever the underlying market data
   changes. A committed fixture makes every CI run deterministic: same
   bytes in, same signals out, on Ubuntu, Windows, and macOS, with no
   network access at all.

Synthetic data is therefore a deliberate engineering choice for
reproducibility, not a claim about the market. The trade-off is stated
plainly below: results computed over this fixture prove plumbing, not
strategy quality.

## What is in the fixture

- 120 candles for BTCUSDT at a 15m interval, in Binance klines JSON shape:
  an array of 12-field arrays.
- Open times run from 1766016000000 to 1766123100000 (milliseconds since
  the Unix epoch), spaced exactly 900000 ms (15 minutes) apart, with no
  gaps or duplicates. In UTC that is 2025-12-18T00:00:00Z through a final
  candle closing at 2025-12-19T05:59:59.999Z. These timestamps are part of
  the generated data; they do not mark real trading sessions.
- Each candle carries the 12 fields of a Binance kline, in order: open
  time, open, high, low, close, volume, close time, quote asset volume,
  number of trades, taker buy base asset volume, taker buy quote asset
  volume, and the unused ignore field (`"0"`). Prices and volumes are
  decimal strings, as the endpoint returns them, so string-to-number
  parsing is tested the same way a real response would test it.
- Prices start near 87000.00 and move in a generated pattern with enough
  direction changes to exercise the MA crossover: over the fixture the
  parity check counts 5 crosses from bar 21 onward (the slow SMA's
  warm-up). That number is a property of the generated series, chosen so
  both signal directions and repeated crosses are covered. It says
  nothing about how often BTCUSDT crosses in reality.

`parity/candles.csv` is the older Step 2 fixture (12 close prices), kept
for history. It is likewise synthetic and carries no market meaning.

## What fixture results do and do not prove

Fixture runs prove:

- the klines parser accepts the testnet response shape, including decimal
  strings and millisecond timestamps;
- candles survive a round trip through the persistent store unchanged;
- replay is deterministic — the same fixture always produces the same
  signals, which is what makes the Rust/Pirbaba parity diff against
  `parity/expected.txt` meaningful;
- the backtest summary arithmetic (fees, slippage, crosses, risk check)
  runs end to end on known input.

Fixture runs do **not** prove:

- that the MA crossover strategy is profitable, accurate, or suitable for
  BTCUSDT at 15m or any other setting;
- anything about real BTCUSDT prices, volatility, liquidity, spreads, or
  fill quality, on testnet or live;
- that a live fetch would succeed from any particular machine — the one
  recorded attempt from the build VM returned HTTP 451.

No profit or accuracy claim may be based on this fixture, in the README,
in a report, or anywhere else. A backtest summary over the fixture is a
debugging and regression artifact. See `docs/BACKTEST_HONESTY.md` for the
reporting rules that apply to any measured result.

## Labelling rules

The fixture file itself is bare JSON with no room for a header comment, so
the label travels with every use of it:

1. **Name it synthetic at every mention.** Docs, CLI output, backtest
   reports, and commit messages refer to it as a "synthetic
   testnet-shaped fixture" (or the machine-readable labels below), never
   as "testnet data", "historical data", "BTCUSDT data", or "market
   data" without the synthetic qualifier in the same sentence.
2. **Machine-readable labels are fixed strings.** The candle store header
   records `source: synthetic-fixture`; backtest summaries record
   `data_source=synthetic_testnet_shaped_fixture`. Code must not emit
   `testnet`, `binance`, or `live` as the source for fixture candles.
3. **Reports carry the reason.** A report built from the fixture states
   that it is synthetic, that the live fetch returned HTTP 451, and that
   CI uses the fixture offline. Dropping that note to make a report look
   like a market result is falsification, not editing.
4. **Numbers keep their qualifier.** Any figure derived from the fixture
   (crosses, SMA values, simulated returns) is quoted as measured "over
   the synthetic fixture", with the fixture named. A bare return figure
   with the qualifier removed must not be published.
5. **No silent upgrades.** Fixture candles must never be merged into,
   averaged with, or presented alongside recorded candles as if they were
   the same kind of data. If recorded testnet data is captured later, it
   lives in a separate file with its own provenance (below), and the two
   are never mixed in one series.

## If recorded testnet data is captured later

A future recorded capture is welcome as an additional fixture, provided it
is labelled as what it is and the synthetic fixture remains for offline
CI. The capture must record, alongside the data file:

- the exact endpoint and query parameters used (testnet only,
  `testnet.binance.vision`; public klines need no API key, and none may
  be used or committed);
- the UTC date and time of the fetch and the machine it was fetched from;
- the symbol, interval, and candle count, and a checksum of the file so
  later edits are detectable;
- a statement that it is recorded **testnet** data — testnet prices are
  not live-market prices and must not be described as such.

Replacing the synthetic fixture's contents with recorded data under the
same filename is not allowed: expected outputs, parity vectors, and every
document that cites the fixture would silently change meaning. A recorded
capture gets a new filename that says so, and `parity/expected.txt` is
regenerated and reviewed in the same change.

## Guardrails that do not change

- Testnet only. The fixture is shaped like testnet data precisely because
  live endpoints are refused; nothing in this document authorises a live
  fetch, and a successful testnet fetch would not either. Enabling live
  trading requires a future explicit approval step by the owner.
- No API keys. Public klines and the fixture both need none; no key may
  be added to the repo, config, or CI to obtain or use candle data.
- No orders. Fetching, storing, replaying, and backtesting candles place
  no orders on any venue, testnet included.
