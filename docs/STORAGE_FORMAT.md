# Candle Store Format

How Trading Bot Expert stores candles, proves a stored file is the file it
claims to be, deduplicates overlapping fetches, and records what happened in
an audit log.

Status: Step 3. The owner gate is **BTCUSDT, 15m timeframe, MA crossover
(fast 9 / slow 21)** as the first strategy. Market data is **Binance Spot
testnet only** (`testnet.binance.vision`), public klines, **no API keys, no
orders, live endpoints refused**. Nothing in this format places, or can
place, an order, and no stored series is evidence of profit or accuracy.

The format logic lives in `crates/store/src/` as pure, dependency-free
modules — `store_file_header.rs`, `store_candle_file.rs`,
`store_candle_binary.rs`, `store_candle_append.rs`, `store_integrity.rs`,
`store_audit_fetch.rs`, plus the Step 2 foundation modules. Pure means: no
file I/O, no network I/O, no credentials. Callers own reading and writing
bytes; these modules own encoding, decoding, merging, and checking. Wiring
into `crates/store/src/lib.rs` is the coordinator's job, and GitHub Actions
CI is the only judge of correctness — until CI is green on the exact commit,
treat the Step 3 modules as unverified. There is no database yet: the
foundation `AuditLog` in `lib.rs` is in-memory, and SQLite persistence is a
later step, not a current claim.

## Representations at a glance

| Representation | Module | Use |
| --- | --- | --- |
| Text store file: comment header + CSV rows | `store_file_header.rs`, `store_candle_file.rs` | Human-readable stored series; the format described first below |
| Fixed-size binary record, 92 bytes | `store_candle_binary.rs` | Append/scan-friendly row encoding with per-record CRC |
| Parity fixture JSON | `parity/btcusdt_15m_fixture.json` | Synthetic, testnet-shaped klines for offline CI and Rust/Pirbaba parity — **not** a store file and **not** fetched data |
| Audit records | `store_audit_fetch.rs`, `lib.rs` | Fetch/replay event log with sequence numbers and a checksum chain |

These are deliberately separate. A fixture is never relabelled as a fetch, a
CSV row never silently becomes a binary record with extra fields invented,
and an audit record never carries a credential (see Redaction below).

## Text store file

One file holds one series: one symbol, one interval, one stated source.
Layout is a six-line comment header, then one CSV line per candle, each
line terminated by `\n`:

```text
# trading-bot-expert candle-store v1
# symbol: BTCUSDT
# interval: 15m
# source: synthetic-fixture
# created: 2026-12-19
# checksum: <8 lowercase hex digits, computed — see Header checksum>
open_time,open,high,low,close,volume
1766016000000,87000.00,87035.00,86605.00,86640.00,12.50000
1766016900000,86640.00,86715.73,86601.00,86676.73,13.87000
```

(The two rows above are copied from the synthetic fixture to show shape;
they are invented prices, not market data.)

### Header

Canonical form is exactly the six lines above, in that order
(`HEADER_LINE_COUNT = 6`, `HEADER_MAGIC = "trading-bot-expert
candle-store"`, `HEADER_VERSION = 1`). Fields:

| Field | Required | Rule |
| --- | --- | --- |
| magic + version | written always; a missing magic line defaults to v1 when parsing | Only `v1` is read or written; any other version is rejected as unsupported, never best-effort parsed |
| `symbol` | yes | Normalized to uppercase, 3–20 characters after normalization (Step 3 gate: `BTCUSDT`) |
| `interval` | yes | Normalized label such as `15m`; aliases like `15min` normalize to `15m`, `timeframe` is accepted as the key |
| `source` | yes — never assumed | One of the source labels below; a file that does not state its source is rejected |
| `created` | no | Free-text creation label (date or fixture name), max 128 characters; empty or missing becomes `unspecified` |
| `checksum` | written always | 8 hex digits; when present on parse it must match the parsed fields or the header is rejected |

Source labels (`HeaderSource`):

| Label | Meaning |
| --- | --- |
| `binance-spot-testnet` | Candles fetched from Binance Spot testnet klines |
| `synthetic-fixture` | Synthetic, testnet-shaped data generated locally |
| `csv-import` | Candles imported from a user-supplied CSV file |
| `manual-entry` | Candles entered or assembled by hand |
| `custom:<slug>` | Any other source, stored as a normalized slug (max 64 characters) |

The testnet/fixture distinction is part of the format on purpose. A
synthetic fixture shaped like testnet data must say `synthetic-fixture`;
writing `binance-spot-testnet` over fixture data is falsification, the same
offence as deleting a losing backtest run. There is no `live` source label,
because live data is out of scope and live endpoints are refused; a custom
label must not be used to smuggle live data in under another name.

Parsing is forgiving about presentation and strict about meaning. Accepted:
`#` or `//` comment prefixes, `key: value` or `key=value`, quoted values,
CRLF line endings, unknown comment keys, and the field aliases named above.
Rejected: missing symbol/interval/source, invalid symbol or interval,
conflicting duplicate fields (the same field stated twice with different
values), unsupported version, and a checksum that does not match. Parsing
stops at the first non-comment data line, so header-looking text inside the
candle body is never picked up as header fields.

### Header checksum

The checksum line is a 32-bit FNV-1a hash over the canonical field values
(version, symbol, interval, source, created label), written as eight
lowercase hex digits. It detects accidental header edits and truncation.
It is **not** cryptographic: anyone can recompute it, so it proves nothing
about who wrote the file. It also covers only the header — body integrity
is the manifest's job (see Integrity).

### Candle rows (CSV body)

Each row is exactly six comma-separated fields
(`CANDLE_CSV_HEADER = "open_time,open,high,low,close,volume"`):

| Field | Type | Rule |
| --- | --- | --- |
| `open_time` | integer | Milliseconds since the Unix epoch, non-negative; the candle's identity within the series |
| `open`, `high`, `low`, `close` | decimal string | Kept exactly as written — trailing zeros and full exchange precision survive a round trip without binary floating point |
| `volume` | decimal string | Same decimal rule; base-asset volume |

A valid decimal string is ASCII digits with at most one decimal point, at
least one digit before the point, and at least one digit after it when a
point is present. Signs, exponents, spaces inside the number, and thousands
separators are rejected. Limits: 64 bytes per decimal field
(`MAX_DECIMAL_BYTES`), 512 bytes per line (`MAX_CANDLE_CSV_LINE_BYTES`).
Whitespace around fields and a trailing `\r` are tolerated on decode; the
encoder writes the canonical tight form. A header line where a data line is
expected is an error in single-line decoding; whole-file decoding accepts
the one optional `open_time,...` header line. A malformed line in a
multi-line text fails the decode with its one-based line number — rows are
never silently skipped.

Decoding checks shape, not market sense. OHLC consistency
(`low <= open, close <= high`, compared as decimal strings so no precision
is lost) is a separate, explicit check (`is_ohlc_consistent`); a row can
decode and still fail consistency, and callers that feed indicators or a
backtest must run that check rather than assume it.

Note what the CSV body does **not** carry: close time, quote volume, trade
count, taker-buy volumes. Those exist in the binary record and in raw
klines JSON. Converting CSV → binary must not invent them; converting
binary → CSV drops them, and that loss must be visible to whoever asked for
the conversion, not discovered later.

## Identity, ordering, and dedupe

A candle's identity is `(symbol, interval, open_time_ms)`. Inside one file
the symbol and interval come from the header, so identity reduces to
`open_time_ms`: each open time appears **at most once**, and rows are stored
**sorted ascending by open time**. `store_candle_key.rs` encodes the same
identity for ordered key-value storage (zero-padded text keys and a 45-byte
big-endian binary key, both sorting by symbol, then interval duration, then
open time) if a later step needs it; the text file does not embed keys.

Duplicates are expected, not exceptional: overlapping fetch pages, a refresh
that re-delivers the still-forming latest candle, or a merge of two fetches
all produce them. Two dedupe layers exist, with different jobs:

- **Series dedupe** (`crates/core/src/data_candle_dedupe.rs`): collapses
  duplicate `open_time`s in an in-memory series under `KeepFirst` (default;
  earliest copy wins) or `KeepLast` (latest copy wins — the usual choice
  when a later copy may carry a corrected close/volume for a forming
  candle). Output order is the order each distinct open time first appeared,
  regardless of policy; `dedupe_and_sort` gives the time-sorted series.
  A `DedupeReport` counts what was collapsed.
- **Store merge** (`store_candle_append.rs`): merges an incoming batch into
  the stored rows. Output is always sorted ascending, one row per open
  time, whatever order either input arrived in. `MergePolicy::NewWins`
  (default) lets a re-delivered candle replace the stored one — the newer
  copy of a forming candle is more complete. `MergePolicy::ExistingWins`
  keeps stored rows immutable and discards incoming duplicates. Within
  either input, the last occurrence of an open time wins before the policy
  is applied across inputs.

Malformed rows never enter the series and never panic the merge: negative
open time, close time before open time, non-finite prices/volume,
`high < low`, or negative volume are dropped and counted. Every merge
returns a `MergeReport` — existing/incoming counts, `appended`, `replaced`,
`duplicates_skipped`, `invalid_dropped`, output `total`, and first/last
open times — so a caller (and the audit log) can state exactly what a fetch
changed instead of "some candles were stored".

Gaps are marked, never filled. On the 15m grid (`900_000` ms), a missing
slot is a hole with a timestamp and no price; there is no forward-fill or
interpolation anywhere in the store path, because an invented price can
manufacture an MA crossover that never happened. Gap analysis
(`crates/core/src/data_gap_policy.rs`) reports completeness
(`present / expected`), groups missing bars into contiguous gaps, counts
off-grid and unusable bars separately, and lets callers require a
contiguous warm-up (21 bars, the slow MA period) that never spans a hole.

## Binary record

`store_candle_binary.rs` encodes one candle as a fixed 92-byte record
(`RECORD_LEN = 92`, version byte `1`), little-endian throughout:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | format version (`1`) |
| 1 | 1 | flags (bit 0 = candle is closed; other bits must be zero) |
| 2 | 2 | CRC-16/CCITT-FALSE checksum, little-endian |
| 4 | 8 | open time, ms since epoch, `i64` |
| 12 | 8 | close time, ms since epoch, `i64` |
| 20 | 8 | open price, `f64` bits |
| 28 | 8 | high price, `f64` bits |
| 36 | 8 | low price, `f64` bits |
| 44 | 8 | close price, `f64` bits |
| 52 | 8 | base-asset volume, `f64` bits |
| 60 | 8 | quote-asset volume, `f64` bits |
| 68 | 8 | number of trades, `u64` |
| 76 | 8 | taker-buy base volume, `f64` bits |
| 84 | 8 | taker-buy quote volume, `f64` bits |

The checksum covers the whole record with the checksum field itself treated
as zero. Encoding validates first, decoding validates after: finite,
positive prices, `low <= open/close <= high`, non-negative volumes, ordered
non-negative timestamps — a corrupted record cannot smuggle in a nonsensical
row even if its CRC were recomputed. Decoding never panics: empty input,
short input, trailing bytes on an exact decode, unsupported version,
unknown flag bits, checksum mismatch, and invalid fields are all distinct
`BinaryError` values. A batch byte length must be a whole multiple of 92;
`record_count` returns `None` otherwise rather than guessing at a partial
tail record. Prices here are `f64`, unlike the CSV body's exact decimal
strings — that precision difference is real, and the CSV form is the one to
keep when exact exchange strings matter.

## Integrity

Three checksums, three scopes, none of them cryptographic:

| Check | Algorithm | Covers | Catches |
| --- | --- | --- | --- |
| Header checksum | FNV-1a 32-bit | Canonical header field values | Accidental header edits, truncation |
| Record CRC | CRC-16/CCITT-FALSE | One 92-byte binary record (checksum field zeroed) | Bit flips and torn writes in a record |
| File manifest | FNV-1a 64-bit | Every line of a text file, per-line and whole-file | Corruption, truncation, added/removed/reordered lines |

The manifest (`store_integrity.rs`) is built from the file's lines at write
time and stored alongside the data by the caller. The whole-file checksum
feeds each line's bytes followed by a single `\n` separator, so line
boundaries are significant: `["ab", "c"]` and `["a", "bc"]` checksum
differently. Verification re-reads the lines and returns an
`IntegrityReport`: status (`ok`, `content mismatch`, `missing lines`,
`extra lines`, or `line count and content mismatch`), expected vs actual
line counts and whole-file checksums, and a per-line mismatch list
(zero-based index, expected/actual checksum and byte length). A failed
verification is a stop, not a warning to click through: the file is not the
series the manifest describes, and indicators or backtests must not run on
it until a human decides whether to re-fetch, restore, or discard it.

FNV-1a and CRC-16 detect accidents. They do not authenticate: anyone who can
edit the file can recompute every checksum in this document. Do not present
a passing integrity check as tamper resistance, and do not store anything
in a candle file that would need real authentication — candle files hold
public testnet or synthetic data and must never hold API keys, account
identifiers, or private account data.

## Audit log

The audit log answers "what did the program do, in what order, and how did
it end" for fetch and replay events. Two layers exist today:

- **Foundation log** (`crates/store/src/lib.rs`): an in-memory `AuditLog` of
  `AuditRecord { time_ms, kind, detail }`. It proves record shape and
  counting only; it persists nothing.
- **Fetch/replay records** (`store_audit_fetch.rs`): structured records
  built by `AuditRecordBuilder`, rendered as a human line, a `key=value` log
  line, a CSV row, or a JSON object. Pure formatting logic; callers own
  wherever the lines are written.

Each structured record carries: a sequence number assigned monotonically
from 1, `kind` (`fetch` or `replay`), `recorded_at_ms`, normalized `symbol`
and `timeframe`, an `outcome` label, `duration_ms` (clamped at zero on clock
skew), a one-line `summary`, ordered detail `fields` (keys unique within a
record, values capped at 200 characters), and a hex FNV-1a checksum over the
record's canonical form. Records built through the builder also embed the
previous record's checksum as a `prev_checksum` field (the first record has
none), forming a chain: editing, deleting, or
reordering an earlier record breaks verification of every later one
(`verify_checksum`). That is tamper-*evidence* against casual edits, with
the same non-cryptographic limit as the file checksums — it is not a
signature.

Outcome vocabularies are closed sets, so reports cannot invent softer words
for a failure:

- Fetch: `success`, `partial`, `empty`, `failed`, `refused`. `refused`
  means the fetch was rejected before any request was made — for example a
  live endpoint or a non-allowlisted symbol — and that refusal is itself
  audited, not silently dropped.
- Replay: `completed`, `completed_no_signals`, `empty_input`, `failed`,
  `aborted`. A replay over the synthetic fixture is audited as a replay over
  fixture data; its signals describe invented prices.

The CSV rendering header is
`seq,kind,recorded_at_ms,symbol,timeframe,outcome,duration_ms,summary,checksum`.

**Redaction:** sensitive-looking field values — anything whose key suggests
a key, token, secret, or password — are replaced with `[REDACTED]` before
they can reach any formatter. This is defence in depth, not permission:
Step 3 uses no API keys at all, so a credential appearing in an audit field
means a bug upstream, and the redaction existing does not make that bug
acceptable.

What an audit record must contain for a fetch, concretely: symbol,
timeframe, source (testnet vs synthetic fixture, matching the store file
header), outcome, candle counts from the `MergeReport` (appended /
replaced / duplicates skipped / invalid dropped), and the resulting series
range. "Fetch ok" with no counts is not an audit trail.

## Fixture provenance and CI

A live fetch from the build VM returned **HTTP 451**, so the committed
fixture `parity/btcusdt_15m_fixture.json` is **synthetic, testnet-shaped,
and labelled as such**: 120 BTCUSDT 15m candles in exact Binance klines JSON
shape (12-element arrays: open time, OHLC and volume as decimal strings,
close time, quote volume, trade count, taker-buy volumes, ignore field),
with invented prices. CI must not depend on the live network, and it does
not: tests and parity run offline against this fixture. Consequences that
must stay attached to any number derived from it:

- Fixture replay/backtest output describes invented prices. It proves the
  data path — parse, dedupe, store, replay, MA 9/21 crossover — and nothing
  about any market.
- A successful live testnet fetch from a machine that is not blocked is a
  separate, manual verification; until it happens, the fetch path is
  verified only against fixture-shaped responses and unit tests.
- If a real testnet fetch later replaces fixture data in a store file, the
  header `source` changes to `binance-spot-testnet` and the audit log
  records the fetch — the file must not keep the fixture label, and fixture
  rows must not be silently mixed into a fetched series.

## Versioning and change rules

- Header version and binary record version are both `1`, and version `1` is
  the only version read or written. An unknown version is rejected, never
  parsed on a best-effort basis.
- Changing a field's meaning, adding a required header field, or changing
  the binary layout requires a new version number and a reader that handles
  both during transition. Quietly redefining v1 bytes is how stored history
  becomes unreadable.
- `store_migration_plan.rs` (Step 2 foundation) models migration planning;
  no migration has run, because there is only one version and no persisted
  production store yet. Do not claim otherwise.

## What this format does not do

- **No orders, no keys, no live data.** Storage holds public testnet klines
  or labelled synthetic data. Live endpoints stay refused; enabling live
  trading would require a future explicit owner approval step, and a stored
  series — however clean — is not that approval.
- **No encryption or authentication.** Checksums detect accidents only.
- **No crash-atomicity claim.** The modules are pure logic; write strategy
  (temp file + rename, fsync, locking against concurrent writers) belongs to
  the caller and is not specified or verified here. Do not describe a store
  file as crash-safe until that caller exists and CI covers it.
- **No database.** No SQLite file, schema, or query layer exists yet.
- **No profit or accuracy claim.** A complete, integrity-checked,
  deduplicated series is a precondition for honest measurement
  (`docs/BACKTEST_HONESTY.md`), not a result.

## Writer/reader checklist

- [ ] Header states symbol, interval, and an honest `source`; fixture data
      says `synthetic-fixture`, never `binance-spot-testnet`.
- [ ] Rows sorted ascending by `open_time`, one row per open time, decimal
      strings preserved exactly.
- [ ] Merge/dedupe policy named (`NewWins`/`ExistingWins`,
      `keep_first`/`keep_last`) and its report counts recorded in the audit
      log.
- [ ] Gaps reported as gaps; no filled or interpolated prices anywhere.
- [ ] Manifest built at write time; integrity verified before indicators,
      replay, or backtest read the file; failure stops the run.
- [ ] Audit record appended for every fetch and replay, including
      `refused` and `failed` outcomes, with counts and source.
- [ ] No API keys, account identifiers, or private data in the store file,
      the manifest, or the audit log.
