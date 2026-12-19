# Pirbaba problems log — Trading Bot Expert dogfood

Protocol: every problem the Pirbaba (Banglish) variant hits is logged here
with minimal repro, expected vs actual, Pirbaba version, severity,
workaround, and recommended agent count; then sent to the Pirbaba creator
chat for fixing there. This repo never patches the Pirbaba compiler.
Version baseline: Pirbaba v0.9.0 (latest release at Step 2, 2026-12-19);
CI installs the released binary via pirbaba-lang `install.sh`.

Triage first: 3 agents (reproduce, root-cause, scope) before scaling.

## P1 — No WebSocket client in std (Binance live streams blocked)
- Repro: bot needs `wss://stream.testnet.binance.vision` kline stream;
  std has net (TCP/UDP) + TlsClient but no WebSocket framing/handshake.
  ```pirbaba
  byabohar std;
  // kaj mul() { dhoro ws = websocket_jog("wss://stream.testnet.binance.vision"); }
  // ^ no such std item exists to call
  ```
- Expected: std WebSocket client (connect, send/recv text frames, ping/pong).
- Actual: feature absent; only raw TCP/TLS.
- Severity: high for the live-data step; not blocking Step 2 foundation.
- Workaround: REST polling over TlsClient in the data step.
- Recommended agents: 30–50 (big std feature), after 3-agent triage.

## P2 — No JSON parser/serializer in std (Binance REST + fixture parsing)
- Repro: Binance klines return JSON arrays; parity fixture is a data file.
  No std JSON item exists to parse either.
- Expected: std JSON parse/stringify.
- Actual: absent. The Banglish variant embeds fixture closes as an array
  literal instead of reading `parity/candles.csv`.
- Severity: high for the market-data step.
- Workaround: hand-rolled narrow parser in bot code, or embedded literals.
- Recommended agents: 10 (small std gap), after 3-agent triage.

## P3 — No HTTP client helper over TlsClient
- Repro: Binance testnet REST needs HTTP/1.1 request building, header and
  chunked-response parsing on top of TlsClient; std has no HTTP helper.
- Expected: std HTTP client wrapper (GET/POST, headers, status).
- Actual: absent; every project must hand-roll HTTP over TLS.
- Severity: medium-high for the market-data step.
- Workaround: hand-rolled minimal HTTP/1.1 in bot code.
- Recommended agents: 10 (small std gap), after 3-agent triage.

## P4 — No GUI library (Pirbaba variant GUI parity impossible today)
- Repro: Rust variant gets an egui GUI in its named step; Pirbaba has no
  windowing/GUI std or library to build the same screens.
- Expected: a Pirbaba GUI library (window, widgets, chart drawing).
- Actual: absent entirely.
- Severity: medium (parity goal), not blocking foundation/CLI steps.
- Workaround: Pirbaba variant stays CLI-only until a GUI library exists;
  Rust GUI proceeds meanwhile.
- Fix home (owner ruling 2026-12-19): full GUI library target (100 agents)
  in its own public repo https://github.com/turjaun985123/pirbaba-gui —
  no GUI library code is built in this trading-bot repo. The Pirbaba
  variant GUI lands when that library exists.
- Recommended agents: 100 (GUI library), after 3-agent triage.

## P5 — No SQLite binding (audit/trade storage)
- Repro: bot storage design is SQLite (candles, trades, audit log); std
  has file IO but no SQLite binding.
- Expected: std or official SQLite binding.
- Actual: absent.
- Severity: medium for the storage step.
- Workaround: append-only file log in the Pirbaba variant.
- Recommended agents: 30–50 (big std feature), after 3-agent triage.

## P6 — Released binary cannot find std outside the project dir (`module not found`)
- Hit in CI run 50507193376 (2026-12-19): after `install.sh`, running
  `pirbaba chalao pirbaba/main.prr` through the `~/.local/bin/pirbaba`
  symlink failed at `byabohar std;` (line 7):
  `error at 7:1 / EN: module not found / Banglish: module paoa jayni`.
- Minimal repro: install via install.sh, then from any repo run a
  `byabohar std;` program through the `~/.local/bin/pirbaba` symlink.
- Expected: std resolves relative to the real install dir (symlink target)
  or via PIRBABA_HOME, as install.sh's own verification promises.
- Actual: std not found from an unrelated directory in the v0.9.0
  release — through the symlink AND via the real binary path
  `~/.local/share/pirbaba/0.9.0/pirbaba` (CI run 50507352570). install.sh
  itself says plainly: "this release cannot find std outside the project
  directory yet"; the exe-dir/PIRBABA_HOME discovery fix is recorded as
  landing in v0.10, not yet released at Step 2.
- Severity: high for every installed user / CI consumer of the release.
- Workaround in this repo's CI (install.sh's own official workaround):
  `cp -r ~/.local/share/pirbaba/<version>/std pirbaba/std` before
  compiling, plus PIRBABA_HOME set to the install dir.
- Recommended agents: 5–10 (install/UX), after 3-agent triage.

## Step 3 update (2026-12-19, BTCUSDT 15m MA crossover)
- No new compiler bug hit. P2 (JSON) and P3 (HTTP helper) remain the
  blockers for the Pirbaba variant fetching/parsing testnet klines
  itself: the Banglish variant still embeds the 120 fixture close prices
  (integer cents) as an array literal, while the Rust variant parses the
  klines JSON fixture and fetches live testnet data via curl.
- Workaround unchanged; fix order requested: P2 + P3 first (10 + 10
  agents after triage), then P1 WebSocket, P5 SQLite, P4 GUI at its gate.
- Note: live testnet fetch from the build VM returned HTTP 451
  (2026-12-19); that is a network/region restriction, not a Pirbaba bug.
  The CI fixture is synthetic testnet-shaped and labelled as such.

## P7 — 120-element array literal: runtime "array index out of bounds" (hit in Step 3 CI)
- Hit in CI run 50510088117 (2026-12-19), Pirbaba v0.9.0: the Banglish
  variant embedded 120 fixture close prices as `[songkhya; 120]` and
  indexed `closes[i]` for i in 20..120 (all in bounds). Runtime failed:
  `error at 18426:44 / EN: array index out of bounds / Banglish:
  array-er shimar baire suchok`, exit 1, no output.
- Minimal repro shape:
  ```pirbaba
  byabohar std;
  kaj mul() -> songkhya {
    dhoro a: [songkhya; 120] = [/* 120 integer literals */];
    dhoro bodlano i: songkhya = 20;
    jotokkhon i < 120 { dhoro x: songkhya = a[i]; i = i + 1; }
    ferot 0;
  }
  ```
- Expected: in-bounds indexing works for any declared array size, or a
  clear compile-time error naming a size limit.
- Actual: runtime OOB trap on in-bounds indices (12-element arrays
  worked in Step 2; suspect a size/capacity limit or literal lowering bug).
- Severity: high — any real data table over the limit traps at runtime.
- Workaround in this repo: split into two `[songkhya; 60]` arrays with a
  `close_at` accessor.
- Recommended agents: 20 (compiler bug), after 3-agent triage
  (bisect the exact size threshold first).

## Step 4 note (2026-12-19)
No new Pirbaba problem class hit. Parity extended to the last 480
recorded candles: opens+closes embedded as sixteen 60-element arrays
(P2 no JSON + P7 array-size trap workarounds combined). The embedding
scale itself is the dogfood signal: a recorded-data variant cannot
read its own dataset until P2 (JSON/CSV parsing help) lands.

## P8 — Many-parameter accessor / large embedded dataset type mismatch (Step 4)
- Hit in CI run 50513500859 (2026-12-19): extending parity to the last
  480 recorded candles with 8-array accessor functions (9-10 parameters)
  failed with `error at 18444:163 / EN: type mismatch` on v0.9.0, with
  no usable source location (offset past end of file).
- Expected: either it compiles, or a located error naming the limit.
- Actual: unlocated type mismatch.
- Severity: medium (blocks larger embedded parity slices).
- Workaround: parity slice reduced to last 120 recorded candles with
  the proven 2-array accessor shape.
- Recommended agents: 20 (compiler bug/diagnostics), after 3-agent
  triage to bisect parameter-count vs locals vs file-size threshold.

## Step 5 note (2026-12-19)

- Dataset extended to 12 months (35,040 candles); parity slice remains
  the last 120 recorded candles, now with an RSI(14)+ATR-regime integer
  summary. High/low arrays embedded as additional 60-element literals
  (P7 workaround); no many-parameter accessor used (P8 workaround).
- P2 JSON / P3 HTTP landed in pirbaba-lang main (`298e7bd3`) but CI
  installs the released v0.9.0 binary, so the variant still does not
  depend on unreleased std. Adoption waits for a Pirbaba release
  containing JSON/HTTP.
- No new Pirbaba problem was hit while writing the Step 5 parity slice;
  if CI surfaces one, it will be logged here as P9 with repro and
  recommended agent count.

## P9 — ATR loop miscompute with declarations inside jotokkhon (Step 5 CI)

- Repro shape: Wilder ATR over embedded high/low/close arrays with
  loop-local `dhoro` declarations inside `jotokkhon` loops (seed loop
  and update loop), integer cents math, released Pirbaba v0.9.0.
  Full code was in `pirbaba/main.prr` at commit `a85e423`.
- Expected: `ATR_BPS_LAST=48`, `RSI_REGIME_TRADES=1`,
  `RSI_REGIME_SUM_BPS=-100` (Rust parity runner and independent
  Python reference agree; RSI_LAST_X100=6411 matched in Pirbaba).
- Actual (CI run 50516774140): `ATR_BPS_LAST=1397`,
  `RSI_REGIME_TRADES=0`, `RSI_REGIME_SUM_BPS=0`. Embedded arrays
  verified byte-equal to the dataset tail, so the divergence is in
  Pirbaba execution of the ATR loops, not the data.
- Severity: high — silent wrong arithmetic in a realistic program.
- Workaround: hoist every loop variable declaration outside the loops
  and rename `atr` to `atr_scaled`; parity then re-checked in CI.
- Recommended agents: 20 (compiler bug) after 3-agent triage to
  bisect whether loop-local declarations, the name `atr`, or slot
  reuse across the two loops is the trigger.

- Update (CI 50516908551): hoisting declarations and renaming did
  NOT fix it — same `ATR_BPS_LAST=1397`. Next workaround: move the
  whole RSI+regime parity computation into its own `kaj` function
  (arrays embedded there), suspecting local-slot pressure/aliasing
  in the large `mul()` (114 `dhoro` declarations). If that fixes
  parity, the trigger is function size/local count, which the
  20-agent fix wave should bisect.

- Update 2 (CI 50517093379): moving the computation into its own
  `kaj` function made released v0.9.0 exit 101 with no output.
  Final workaround: parity volatility gate uses Wilder mean
  |close change| instead of high/low ATR in BOTH variants
  (`VOL_BPS_LAST=27`, same trade, RSI_REGIME_SUM_BPS=-100), so no
  high/low arrays are needed. P9 itself remains open for the
  creator chat: ATR version at commit `a85e423` is the repro.
