# Pirbaba variant (Banglish)

Same bot, second variant, written in Pirbaba Banglish (`.prr`) to dogfood
Pirbaba on a real project. Step 2 slice: the parity foundation (SMA signal
+ risk rule) producing byte-identical output to the Rust variant on the
shared fixture in `../parity/`.

Run: `pirbaba chalao pirbaba/main.prr` (install via pirbaba-lang install.sh).

Every Pirbaba problem this variant hits is logged in
`../docs/PIRBABA_PROBLEMS.md` and sent to the Pirbaba creator chat; this
repo never patches the Pirbaba compiler. Known std gaps today: no
WebSocket, JSON, HTTP helper, GUI, or SQLite (net/TlsClient/crypto exist).
