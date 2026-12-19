use tbe_cli::{parse_command, Command};

fn main() {
    let arg = std::env::args().nth(1);
    match parse_command(arg.as_deref()) {
        Command::Status => println!("foundation: no market session running"),
        Command::Backtest => println!("backtest engine lands in its named step"),
        Command::Paper => println!("paper trading lands in its named step"),
        Command::Live => {
            eprintln!("live trading is disabled: testnet/paper only until explicit owner approval");
            std::process::exit(2);
        }
        Command::Kill => println!("kill switch: no session running"),
        Command::Help => println!("usage: trading-bot <status|backtest|paper|live|kill>"),
    }
}
