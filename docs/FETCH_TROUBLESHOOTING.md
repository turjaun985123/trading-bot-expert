# Fetch Troubleshooting

What to do when `fetch` fails in Step 3, and — just as important — what
not to do. Every failure below has a legitimate fix or an offline
fallback; none of them is fixed by switching endpoints, adding
credentials, or routing around a refusal.

## Scope reminder

Step 3 fetch is deliberately narrow, by owner gate (2026-12-19):

- **Testnet only.** The only host ever contacted is
  `testnet.binance.vision` (Binance Spot testnet), over HTTPS. There is
  no live base URL to select, and the `live` command is refused.
- **No API keys.** Public klines need no authentication. No key,
  secret, signature, or signed request exists in this step, so no
  fetch failure is ever an authentication problem.
- **No orders.** Fetch reads public market data only. It cannot place,
  cancel, or query an order, on testnet or anywhere else.
- **One symbol, one timeframe.** BTCUSDT at 15m, feeding the MA
  crossover (fast 9 / slow 21). Symbol and interval are fixed in the
  request the CLI builds; only `--limit` (1..=1000, default 100) and
  `--out PATH` are options.

The command is:

```text
trading-bot fetch [--limit N] [--out PATH]
```

Because the workspace carries zero external crates, HTTPS transport is
delegated to the system `curl` binary, invoked directly (no shell) as
`curl -fsS --max-time 20 <testnet klines URL>`. On success the raw
response is written to `--out` (default
`data/btcusdt_15m_testnet.json`), validated, and merged into the candle
store. On failure nothing is written and the error message carries
curl's own words, so read it before guessing.

No fetch outcome says anything about strategy quality. Testnet prices
are test-environment prices, not live-market prices, and this project
makes no profit or accuracy claim from any data source.

## Quick triage

| Symptom | Likely cause | Retry unchanged? | Section |
| --- | --- | --- | --- |
| `curl: (22) The requested URL returned error: 451` | Testnet refuses this network/region (legal/geographic) | No — will fail identically | [HTTP 451](#http-451-unavailable-for-legal-reasons) |
| `could not run curl (...); install curl to fetch` | `curl` missing or not on `PATH` | No — install first | [curl missing](#curl-missing-or-not-on-path) |
| `curl: (6) Could not resolve host` | DNS failure / offline | Yes, after fixing connectivity | [Network failures](#network-failures-no-http-response) |
| `curl: (7) Failed to connect` | Connection refused/blocked, firewall, proxy | Yes, after fixing connectivity | [Network failures](#network-failures-no-http-response) |
| `curl: (28) ... timed out` | Slow or dead network path (20 s cap) | Yes, once or twice | [Network failures](#network-failures-no-http-response) |
| `curl: (35)` / `curl: (60)` | TLS handshake / certificate problem | No — fix TLS first | [Network failures](#network-failures-no-http-response) |
| `curl: (22) ... error: 429` or `418` | Rate limit / temporary IP ban | No — wait first | [Other HTTP errors](#other-http-errors) |
| `curl: (22) ... error: 5xx` | Transient testnet server problem | Yes, after a short wait | [Other HTTP errors](#other-http-errors) |
| `curl: (22) ... error: 4xx` (not 418/429/451) | Request rejected | No — fix the request | [Other HTTP errors](#other-http-errors) |
| `limit must be in 1..=1000` | Bad `--limit`, rejected before any network call | No — fix the value | [Other HTTP errors](#other-http-errors) |

To see the bare HTTP status yourself, without the CLI, run the same
public testnet request read-only:

```sh
curl -sS -o /dev/null -w '%{http_code}\n' --max-time 20 \
  'https://testnet.binance.vision/api/v3/klines?symbol=BTCUSDT&interval=15m&limit=5'
```

That prints `200` when the testnet serves your network, `451` when it
refuses it, and a curl error (no status) when the request never
arrives. It sends no key and places no order; it is the same public
endpoint the CLI uses.

## HTTP 451 (Unavailable For Legal Reasons)

**What it means.** The testnet endpoint received the request and
refused to serve it for legal or geographic reasons. It is a property
of where the request comes from — the network/region the endpoint sees
— not of your command, your limit value, or your machine's clock. This
is not hypothetical: a live fetch from the project's build VM to
`testnet.binance.vision` returned HTTP 451, which is why Step 3's
committed test data is a synthetic, testnet-shaped fixture instead of
a recorded capture (see `docs/FIXTURE.md`).

**What will not fix it:**

- Retrying. The identical request from the same network fails
  identically. The CLI reports 451 with a dedicated hint rather than
  retrying, and you should not loop it in a script either — that only
  adds load against a refusal.
- API keys. Public klines need none, Step 3 has none, and a key would
  not change a legal/geographic refusal. Do not create or paste keys
  anywhere to chase this error.
- A different symbol, interval, or limit. The refusal is about the
  requester, not the parameters.
- Switching to a live Binance endpoint "just for data". That is
  refused by design: Step 3 is testnet-only, there is no live URL in
  the program, and a fetch failure does not authorise adding one.
  Enabling live anything requires a future explicit owner approval
  step.
- Routing around the refusal (proxy, mirror, alternate host chosen to
  evade it). The project does not evade a legal refusal, and neither
  should a user acting on its behalf.

**What to do instead:**

1. Work offline with the bundled synthetic fixture
   (`parity/btcusdt_15m_fixture.json`, 120 synthetic testnet-shaped
   candles, labelled as synthetic). Replay, backtest summary, and the
   Rust/Pirbaba parity check all run on it with no network at all —
   that is exactly what CI does, since CI must not depend on live
   network.
2. If you legitimately have access to a network where
   `testnet.binance.vision` is served (for example your own machine on
   a connection where the status check above prints `200`), run
   `fetch` there and bring the output file back. Record where and when
   it was fetched if the data will be committed or cited; it is
   testnet data and must be labelled as such, never merged into the
   synthetic fixture (see `docs/FIXTURE.md`).
3. Treat a persistent 451 as a known environment limitation, not a
   bug in the CLI. The unverified item it leaves open — a real
   testnet round-trip from a served network — is recorded in
   `docs/MARKET_DATA.md`; closing it needs a successful fetch, not a
   workaround.

## curl missing or not on PATH

**What it means.** Fetch shells out to the external `curl` program
(zero external crates, so no built-in HTTPS client), and the program
could not be started: `could not run curl (...); install curl to
fetch`. Nothing was sent over the network, and no other command is
affected — replay and backtest over the fixture need neither curl nor
network.

**Fix:**

1. Check whether curl exists: `curl --version`. If that fails in the
   same shell that runs the CLI, curl is missing or off `PATH`.
2. Install it with your system package manager, for example
   `sudo apt install curl` (Debian/Ubuntu), `brew install curl`
   (macOS, though macOS ships curl by default), or
   `winget install curl.curl` (Windows 10/11 also ship `curl.exe`).
3. If curl is installed but the CLI still cannot start it, check that
   its directory is on the `PATH` of the shell or service running the
   CLI — a GUI-launched or cron-launched process often has a shorter
   `PATH` than your interactive shell. On Windows, beware the
   PowerShell `curl` alias for `Invoke-WebRequest`; the CLI invokes
   the real `curl.exe` binary, so what matters is that `curl.exe` is
   findable on `PATH`.
4. Retrying before installing is pointless: this failure is identical
   on every attempt until curl exists.

Do not "fix" this by editing the program to call a different tool or
endpoint. If a future step replaces the curl transport, it will be a
named, reviewed change, not a troubleshooting shortcut.

## Network failures (no HTTP response)

**What it means.** The request never got an HTTP response: DNS,
connection, TLS, or the 20-second timeout failed first. Unlike 451,
this is a local network problem, not a refusal by the server, and it
is the one category where retrying after a fix is expected to work.

By curl exit code:

- **(6) Could not resolve host** — DNS could not resolve
  `testnet.binance.vision`. Check you are online, check DNS
  (`nslookup testnet.binance.vision` or your OS equivalent), and check
  for a captive portal or VPN that intercepts DNS. If every hostname
  fails, it is your connection, not the testnet.
- **(7) Failed to connect** — the name resolved but the TCP connection
  failed. Check outbound HTTPS (port 443) is allowed: corporate
  firewalls and proxies commonly block it. If your network requires a
  proxy for ordinary outbound access, curl honours the standard
  `https_proxy` environment variable; that is for reaching the
  internet through your own network's sanctioned path, never for
  evading a 451 (see above — if the proxied request then returns 451,
  that refusal stands).
- **(28) Timeout** — no complete response within `--max-time 20`.
  Retry once or twice; a 15m strategy gains nothing from aggressive
  polling. Persistent timeouts point at a dead or filtered network
  path, so debug connectivity (the status-check command above)
  rather than raising limits in the code.
- **(35) TLS handshake / (60) certificate problem** — the encrypted
  connection itself failed. Check the system clock (a badly wrong
  clock breaks certificate validity), check that your CA bundle is
  current, and check whether a TLS-intercepting proxy is presenting a
  certificate curl does not trust. Do not disable certificate
  verification (`-k`/`--insecure`) to get past this: the CLI does not
  pass it, and a fetch that cannot verify it is talking to
  `testnet.binance.vision` should not be trusted as market data.

If you are simply offline, that is a supported state, not an error to
fight: use the synthetic fixture. Replay and backtest are offline by
design and CI runs them that way.

## Other HTTP errors

The testnet answered, but with an error status instead of klines.
curl's `-f` flag turns that into exit code 22 with the status in the
message.

- **429 (rate limit) / 418 (temporary IP ban).** Binance meters REST
  traffic by request weight; 429 means slow down, and repeated 429s
  escalate to a 418 auto-ban during which retrying early only extends
  the ban. Step 3's normal use (one fetch of at most 1000 candles,
  default 100) is far inside any sane budget, so hitting this means a
  script is looping fetch. Stop the loop, wait — honour any
  `Retry-After` the venue sends — and fetch at candle cadence at
  most: a 15m timeframe cannot use data faster than candles close.
  See the rate-limit design in `docs/MARKET_DATA.md`.
- **5xx.** A transient testnet-side problem. Wait a short while and
  retry once. If it persists, fall back to the fixture and try again
  later; do not hammer a struggling testnet.
- **Other 4xx.** The request itself was rejected. Step 3 fixes symbol
  (`BTCUSDT`) and interval (`15m`) in the URL it builds, so the usual
  suspect is `--limit`: values outside 1..=1000 are rejected locally
  (`limit must be in 1..=1000`) before any network call, and 1000 is
  the endpoint's per-request ceiling. No API key is needed or
  accepted for public testnet klines, so a 4xx is never fixed by
  adding one.
- **Malformed or unexpected body on a 200.** Fetch validates the
  parsed candles before storing anything; a parse or validation error
  after a successful HTTP response means the payload was not the
  expected klines shape. Keep the raw output file and the exact error
  message for a bug report. Do not hand-edit rows into shape and
  store them as if fetched — fabricated candles presented as fetched
  data are falsification, the same rule that governs the fixture.

## What never to do

These come up every time fetch fails, so they are stated once,
plainly:

- **Never fall back to a live endpoint.** Not for data, not
  temporarily, not behind a flag. Testnet-only is the owner-gated
  design; `live` is refused and stays refused until a future explicit
  approval step changes it.
- **Never add API keys to fix a fetch.** Step 3 has no keys, needs
  none, and no fetch failure in this document is an auth failure.
  Keys in the repo, config, or CI are a security incident, not a fix
  (see `docs/SECURITY.md`).
- **Never evade a 451.** No proxy, mirror, or alternate host chosen to
  get around a legal/geographic refusal.
- **Never present fixture output as fetched data.** The fixture is
  synthetic and labelled as such everywhere it is used; a fetch
  failure does not upgrade it into market data, and results over it
  support no profit or accuracy claim.
- **Never retry in a tight loop.** 451, missing curl, and 4xx fail
  identically until something changes; 429/418 get worse with
  retries. Fix the cause or wait, then fetch once.

## Reporting a fetch problem

Include, verbatim where possible:

- the exact command line (including `--limit`/`--out`);
- the full error message, including the curl exit code and any HTTP
  status;
- the output of the read-only status check above (`200`, `451`, or
  the curl error) from the same machine and network;
- OS and `curl --version` output;
- whether the offline fixture path works (`replay` over
  `parity/btcusdt_15m_fixture.json`), which separates fetch problems
  from replay/backtest problems.

There are no credentials in Step 3, so a correct report never
contains a key or secret. If you find yourself about to paste one,
stop — it does not belong to this program.
