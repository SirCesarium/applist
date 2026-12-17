mod cmd;
mod pretty;

use clap::Parser;

#[derive(Parser)]
#[command(name = "applist", version)]
struct Cli {
    #[command(subcommand)]
    command: cmd::Commands,
}

fn main() {
    let cli = Cli::parse();
    cli.command.run();
}
