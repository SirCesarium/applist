mod list;

use clap::Subcommand;

#[derive(Subcommand)]
pub enum Commands {
    List(list::List),
}

impl Commands {
    pub fn run(self) {
        match self {
            Commands::List(cmd) => cmd.run(),
        }
    }
}
