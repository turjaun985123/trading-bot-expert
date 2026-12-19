# Security Policy — Trading Bot Expert

## Current status (Step 2 foundation)

Trading Bot Expert is a Rust CLI + GUI trading bot in its foundation step.
The owner decision recorded on 2026-12-19 is:

- **Crypto first, Binance Spot testnet only.**
- **No API keys** — not in this repository, not required to build, test, or
  run anything in this step.
- **No live trading.** Live Binance endpoints are unreachable by design, and
  enabling them requires a future, explicit owner approval step (see
  "The live-trading gate" below). No flag, config value, environment
  variable, or GUI setting in this step turns live trading on.
- **No profit or accuracy claims.** Nothing in this project guarantees
  returns or prediction accuracy. Any future performance statement must come
  from measured backtest or paper-trading results on named data, with fees
  and slippage modelled.

The core engine stays market-agnostic. The only exchange adapter is
`crates/brokers/binance`, and it contains public market-data types and
endpoint configuration for the Spot testnet only: no keys, no signed
requests, no order placement.

This document is a set of rules for contributors and agents working in this
repository. It does not promise that the software is secure, audited, or fit
to trade real funds — it is none of those things at this stage.

## Rule 1: No secrets in the repository — ever

The following must never be committed, in any file, on any branch:

- Exchange API keys or API secrets (testnet or live).
- Passwords, passphrases, PINs, one-time codes, or recovery codes.
- Private keys of any kind (SSH, TLS, wallet, signing).
- Session cookies, bearer tokens, or other auth tokens.
- `.env` files or local config files containing any of the above.
- Screenshots, logs, database dumps, or test fixtures that contain any of
  the above, even partially masked if the remainder is guessable.

This applies equally to source code, comments, doc examples, commit
messages, issue and pull-request text, CI workflow files, and test data.
"Example" values must be obviously fake (for example
`api_key = "<your-key-here>"`), never a real credential with a few
characters changed.

The repository `.gitignore` already excludes `.env`, `config.local.toml`,
and `*.db`. That is a seatbelt, not a guarantee: `git add -f`, a renamed
file, or pasting a secret into a tracked file all bypass it. Check
`git status` and the staged diff before every commit.

### If a secret is committed anyway

Deleting it in a follow-up commit is **not** enough — it remains in git
history and in every clone. Treat any committed credential as compromised:

1. Revoke or rotate the credential at the provider first. This is the step
   that actually limits the damage.
2. Tell the owner immediately; do not quietly rewrite history on your own.
3. Only then, with the owner's decision, purge it from history if needed.

The same applies to a secret pasted into chat, an issue, or a log shared
with anyone: rotate it, don't just delete the message.

## Rule 2: Testnet only, enforced in code

Testnet-only is a code property, not just a policy sentence. In this step:

- The Binance adapter's single base URL is the Spot testnet,
  `https://testnet.binance.vision` (`TESTNET_BASE_URL` in
  `crates/brokers/binance`). There is deliberately no live URL constant.
- GUI settings validation rejects any REST base URL that is not the Spot
  testnet endpoint and rejects `testnet_only = false`
  (`crates/gui/src/gui_settings.rs`).
- The CLI `live` command is refused: it prints that live trading is
  disabled and exits non-zero (`crates/cli/src/main.rs`).

Contributors must not weaken these guards:

- Do not add a live endpoint constant, a "production" profile, or a config
  switch that selects one.
- Do not accept an arbitrary user-supplied base URL for exchange traffic.
  An endpoint allowlist (testnet only) is what stops a typo or a malicious
  config from silently pointing the bot at a real-money venue — or at an
  attacker's server.
- Do not add signed-request code (HMAC signing, `X-MBX-APIKEY` headers, or
  equivalents) in this step. Public testnet market data needs no
  authentication; the moment signing code exists, someone will paste a real
  key into it.
- Keep TLS certificate verification on for every network call, when network
  calls land. No "accept invalid certificates" debug switches.

Any change that touches endpoint selection, authentication, or order
placement needs the owner's explicit approval for that step before it is
written, not after.

## Rule 3: Where credentials may live in a future step

No step so far needs credentials at all. When a future, owner-approved step
first needs testnet keys, they must be supplied from outside the repository:

- Environment variables or an OS keyring / secret store, read at runtime.
- Never as CLI arguments — arguments are visible in process listings and
  shell history.
- Never in a config file that is tracked by git. Local config files stay
  gitignored, and committed example configs contain placeholders only.
- Never printed: keys and secrets must not appear in logs, error messages,
  panic output, debug formatting (`{:?}`) of config structs, audit records,
  exported CSVs, or the GUI. If a struct can hold a secret, its `Debug`
  implementation must redact it.
- Least privilege: if a provider offers permission scopes, request the
  minimum (for example, trading without withdrawal permission). A key that
  cannot withdraw funds limits the damage if it leaks.

Until that step is approved, do not add credential fields "for later" to
config, GUI settings, or storage schemas. Unused secret-handling code is
attack surface with no benefit.

## Rule 4: Treat all external data as hostile

Market data, config files, imported CSVs, and database contents are
untrusted input:

- Validate symbols, intervals, numeric ranges, and timestamps before use;
  reject rather than silently clamp where a wrong value could change an
  order's meaning.
- Money and quantities are decimal values, never binary floats, so rounding
  cannot quietly create or destroy funds in accounting.
- Every order — paper or testnet — passes the risk engine (position size,
  exposure, daily loss, drawdown, kill switch) before execution. No code
  path may place an order that bypasses risk checks, including "manual"
  orders from the GUI.
- The kill switch must work when other things are broken: it stops new
  orders first and asks questions later.
- Audit records should capture every decision and order attempt, without
  recording secrets (Rule 3).

## Rule 5: Dependencies and CI

- GitHub Actions CI is the only judge of builds, lint, and tests for this
  project. A green local run is not proof; an unverified claim must be
  labelled unverified.
- CI workflows must not contain secrets, and no workflow in this step needs
  any. Do not add `secrets.*` references, deployment steps, or
  `pull_request_target` triggers without owner approval — each one expands
  what a compromised dependency or pull request can reach.
- Prefer few, well-maintained dependencies. A new dependency is new code
  running with the bot's privileges; justify it in the change description.
  Pin versions through `Cargo.lock` and review lockfile diffs like code.
- Do not run install scripts, binaries, or code fetched from the network as
  part of building this project outside of Cargo's normal dependency
  resolution.

## The live-trading gate

Live trading is out of scope until **all** of the following exist and the
owner explicitly approves a live step by name:

1. Paper trading on testnet with measured results over a soak period.
2. Walk-forward backtest validation with fees and slippage modelled.
3. A tested kill switch and hard loss limits (daily loss, max drawdown,
   position and exposure caps) enforced in the risk engine.
4. Credential handling per Rule 3, reviewed as its own change.
5. A separate, deliberate change that introduces live endpoints — never a
   config flip bundled into an unrelated commit.

Until then, any code, doc, or message suggesting the bot can trade real
money, or implying guaranteed profit or accuracy, is a defect. Remove it
and flag it to the owner.

## Reporting a security problem

There is no dedicated security contact or disclosure programme for this
project yet, and no response time is promised. If you find a vulnerability
or a leaked credential:

- Do **not** open a public issue containing the secret or exploit details.
- Contact the repository owner privately with a description of the problem,
  the affected files or commits, and whether any real credential is
  involved (without sending the credential itself).
- If a credential of yours was exposed through this repository, revoke or
  rotate it at the provider immediately — do not wait for a reply.

## Pre-commit checklist

Before committing or pushing, confirm:

- [ ] No API keys, secrets, tokens, passwords, or private keys anywhere in
      the diff, commit message, or attached files.
- [ ] No live exchange endpoint, signed-request code, or credential field
      added.
- [ ] Testnet guards (adapter base URL, GUI settings validation, CLI
      `live` refusal) unchanged or strengthened, never weakened.
- [ ] No new CI secrets, deployment steps, or workflow triggers.
- [ ] No profit, accuracy, or "safe to trade live" claims in code, docs, or
      UI text.
- [ ] `git status` shows no `.env`, local config, database, or log files
      staged.
