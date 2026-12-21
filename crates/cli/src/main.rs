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
    // Rust ignores SIGPIPE by default, which turns `applist list | head` into a panic.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let cli = Cli::parse();
    cli.command.run();
}
