# Configuration design

How Trading Bot Expert is configured, where secrets may and may not live,
and which settings no configuration value is allowed to change.

## Status (honest)

Step 2 foundation. What exists today:

- A dependency-free `key = value` parser in
  `crates/cli/src/cmd_config_parse.rs`: sections, comments, quoted values,
  duplicate-key rejection, typed getters (bool / integer / finite float /
  comma-separated list), and line-numbered errors. It parses text handed to
  it; it performs no file or network I/O.
- A GUI settings model in `crates/gui/src/gui_settings.rs` that validates
  display preferences and accepts exactly one exchange endpoint: the
  Binance Spot testnet (`https://testnet.binance.vision`).
- The Binance adapter crate (`crates/brokers/binance`) hard-codes that same
  testnet base URL as its only endpoint constant. There is deliberately no
  live URL constant in the crate.

What does **not** exist yet, and what this document therefore describes as
design rather than behaviour:

- No config-file discovery or loading is wired into the `trading-bot`
  binary; `main.rs` does not read a config file today.
- No environment-variable layer, no `--config` flag handling, and no
  merging of file values with CLI flags.
- No secret storage of any kind. There are no API keys in this project,
  no signed requests, and nothing that needs a credential: the testnet
  adapter uses public market data only.
- No live mode. The `live` command is refused, and no configuration value
  can enable it (see "Invariants" below).

Nothing in configuration makes the bot accurate or profitable, and no
setting in this document should be read as a performance claim. Results
come only from measured backtest / paper-trading runs on named data, with
fees and slippage modelled.

## Invariants: settings configuration cannot change

These are owner-gate rules (2026-12-19), enforced in code, not defaults
that a file or flag can override:

1. **Binance Spot testnet only.** The only reachable exchange endpoint is
   `https://testnet.binance.vision`. A config value naming any other host
   — including Binance's live hosts — must be rejected at load time, not
   honoured. There is no `live = true`, no `base_url` override, and no
   environment variable that changes this.
2. **No API keys.** Until a later, explicitly approved step introduces
   signed requests, the program has no credential fields at all. A config
   key that looks like a credential (`api_key`, `secret`, `token`,
   `password`, …) must be rejected with an error that names the key but
   never echoes its value.
3. **Live trading requires its own approval step.** Per the charter, live
   readiness is Step 9 and needs the owner's explicit approval, small
   size, hard loss limits, and a tested kill switch. It will arrive as a
   code change with its own review — never as a config toggle flipped in
   an existing build.
4. **Risk limits fail closed.** A missing, malformed, or out-of-range
   risk value stops startup with an error. It never falls back to
   "unlimited", and a parse failure never silently substitutes a looser
   limit than the one written in the file.

If a future step legitimately changes one of these, this document and the
code change together in that step, with the owner's decision recorded the
same way the testnet decision is recorded in `docs/CHARTER.md`.

## Format

The config format is the one the existing parser implements — a small,
conservative `key = value` text format, chosen over a general-purpose
format (TOML/JSON/YAML) so the foundation needs no new dependency and the
grammar stays auditable:

```ini
# Comments start with # or ;
symbol = BTCUSDT
symbols = BTCUSDT, ETHUSDT, SOLUSDT
dry_run = true

[risk]
max_drawdown_pct = 5.0
max_position = 0.25
```

Rules, as implemented by the parser:

- Blank lines and full-line comments are ignored; inline comments start
  with `#` or `;` when preceded by whitespace and not inside quotes.
- `[section]` prefixes subsequent keys: the example above stores
  `risk.max_drawdown_pct` and `risk.max_position`.
- Keys contain ASCII letters, digits, `_`, `-`, and `.`; they may not
  start or end with `.` or contain `..`.
- Values may be unquoted, single-quoted (literal), or double-quoted
  (with `\n`, `\t`, `\\`, `\"` escapes).
- **Duplicate keys are an error.** A typo cannot silently override a risk
  limit defined earlier in the file; the second definition fails with its
  line number.
- Typed reads reject bad values instead of guessing: booleans accept only
  `true/false`, `yes/no`, `on/off`, `1/0` (case-insensitive); floats must
  be finite (`inf` and `NaN` are rejected so they cannot reach risk
  math); integers must parse as integers.
- Every parse error carries a 1-based line number so the owner can find
  the offending line without guessing.

Design rules for the loader when it is wired up (not yet implemented):

- **Unknown keys are errors.** The parser itself accepts any well-formed
  key; the loader must check keys against the known schema and reject
  unknown ones, so a misspelled `max_drawdown_pct` cannot be silently
  ignored while the bot runs on a default.
- **Money is decimal text, never binary float.** Amounts and prices are
  written as decimal strings (e.g. `max_position = 0.25`) and parsed by
  the core decimal type. The parser's float getter exists for ratios and
  percentages; it must not be used for money.
- **A schema version key** (`schema_version = 1`) will be required once
  the loader lands, so a future format change fails loudly on an old file
  instead of misreading it.
- The example keys above are illustrative of the format. The authoritative
  key list will be the loader's schema, documented here when it lands;
  until then, no key in any example should be assumed to do anything.

## Where the file lives, and precedence

Design for the loader step; none of this is wired yet.

- An explicit `--config <path>` flag names the file. Without it, the bot
  looks in the per-user config directory for the platform
  (`~/.config/trading-bot-expert/` on Linux,
  `~/Library/Application Support/trading-bot-expert/` on macOS,
  `%APPDATA%\trading-bot-expert\` on Windows).
- The current working directory is **not** searched implicitly. A config
  file dropped into whatever directory the bot happens to be launched
  from — for example inside a downloaded archive — must not be able to
  change risk limits. Loading a file from the working directory requires
  naming it explicitly with `--config`.
- If no file exists, the bot runs on built-in defaults, which are the
  safest values (testnet, dry-run/paper behaviour, conservative risk
  caps), and says so in its startup output.
- Precedence, highest first: **CLI flags → environment variables →
  config file → built-in defaults.** Environment variables are for
  non-secret operational settings only (see below), use a `TBE_` prefix,
  and follow the same validation as file values.
- Precedence never applies to the invariants above: no layer can select a
  live endpoint, supply a credential, or disable the kill switch.
- On Unix, the loader will warn if the config file is group- or
  world-writable; the recommended permission is `0600` even though the
  file holds no secrets, because it does hold risk limits.

Both front-ends share this design: the CLI and the GUI read the same
config model from the same engine code, so a risk limit means the same
thing in both. GUI-only display preferences (theme, density, refresh
interval, watchlist) live in the GUI settings model and are validated
there; they cannot reach the risk or broker layers.

## Secrets: none now, secure storage later

Today there is nothing to store: public testnet market data needs no
credential, and this project holds no API keys anywhere — not in code,
not in config, not in chat, not in CI.

When a later approved step adds signed requests (testnet first), secrets
will be handled under these rules:

- **Secrets never go in the config file.** The file may name a credential
  by reference only, for example `credential = keyring:binance-testnet`,
  where the value after the prefix is a lookup name, not key material.
- **Secrets live in the operating system's secure storage**: Windows
  Credential Manager, macOS Keychain, or the Linux Secret Service
  (via the platform keyring). The bot reads a secret from there at the
  moment it needs to sign, and holds it in memory only for that use.
- **Secrets never travel via CLI flags or environment variables.** Flags
  are visible in process listings and shell history; environment
  variables leak to child processes and crash reports. Both are banned
  as credential channels, which is why the environment layer above is
  non-secret only.
- **Secrets are never logged or displayed.** Log lines, status output,
  error messages, and the audit log may record *which* credential was
  used (its reference name) and never its value. Secret-holding types
  must not derive `Debug` in a way that prints the value, and error
  paths that reject a credential-looking config key must not echo it.
- **Least privilege at the exchange.** Any future key is created with the
  minimum permissions the approved step needs, withdrawals disabled, and
  IP-restricted where the exchange supports it. Testnet keys and any
  future live keys are separate credentials with separate references;
  a testnet credential must never be usable against a live endpoint,
  which the testnet-only invariant already prevents in code.
- **Rotation and revocation are owner actions.** Replacing a key means
  updating the OS secure storage entry and revoking the old key at the
  exchange; the config file does not change. If a key is ever suspected
  exposed (committed, pasted, logged), it is revoked first and replaced
  second — editing it out of a file or history is not remediation.
- **CI never holds trading credentials.** GitHub Actions runs format,
  clippy, tests, and builds only; no workflow needs or receives an
  exchange key, testnet or otherwise.

Introducing any of this requires the step that introduces signed
requests to be explicitly approved first. Until then, the correct number
of credentials in this project is zero, and a change that adds a place to
put one is out of scope.

## Validation and failure behaviour

Configuration is validated completely before any market session starts:

- Parse errors, duplicate keys, unknown keys, credential-looking keys,
  non-testnet endpoints, and out-of-range risk values all abort startup
  with a specific, line-numbered (where applicable) error and a non-zero
  exit code. The bot never starts "mostly configured".
- Validation is total, not first-error-only where that is cheap: the
  owner should be able to fix every problem in one edit round.
- The effective configuration (with secrets absent by construction) is
  printed or logged at startup and recorded in the audit log, so a
  backtest or paper run can be tied to the exact settings that produced
  it. A result that cannot name its configuration is not evidence.
- Changing risk limits mid-session is not a config reload feature: limits
  are read at startup, and tightening or loosening them means restarting
  with a new file, which the audit log records. The kill switch remains
  the in-session emergency control.

## Testing

Config behaviour is verified the same way as everything else in this
workspace: GitHub Actions CI is the judge (`cargo fmt --check`, clippy
with `-D warnings`, tests, build on Ubuntu, Windows, and macOS). The
parser already carries unit tests for sections, comments, quoting,
duplicates, typed getters, and malformed input. When the loader lands,
its tests must cover at minimum: unknown-key rejection,
credential-looking-key rejection without value echo, non-testnet endpoint
rejection, precedence order, and fail-closed behaviour on malformed risk
values.
