//! `nafs`: Nafs-Aql in the terminal.

use clap::{Parser, Subcommand, ValueEnum};
use nafs_tui::api::Client;
use nafs_tui::ask::{self, AskOptions};
use nafs_tui::runtime::{self, Options};
use nafs_tui::theme::ThemeName;
use std::io::{IsTerminal, Read};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "nafs",
    version,
    author = "Dirac R&D Team",
    about = "Nafs-Aql in the terminal: chat with two models, one quick and one thorough",
    after_help = "Run without a command for the full-screen chat. In it, press ? for the keys and type / for commands.\n\
                  Documentation: docs/operations/tui.md"
)]
struct Cli {
    /// Address of the Nafs-Aql gateway
    #[arg(
        long,
        global = true,
        env = "NAFS_GATEWAY_URL",
        default_value = "http://127.0.0.1:8080",
        value_name = "URL"
    )]
    url: String,
    /// Access token, when the gateway asks for one
    #[arg(
        long,
        global = true,
        env = "NAFS_TOKEN",
        hide_env_values = true,
        value_name = "TOKEN"
    )]
    token: Option<String>,
    /// Colours: dark, light or none. NO_COLOR also turns colours off
    #[arg(long, global = true, value_enum)]
    theme: Option<ThemeArg>,
    /// Leave the mouse to the terminal (so text can be selected without holding Shift)
    #[arg(long)]
    no_mouse: bool,
    /// Draw every screen from scripted examples into text files in DIR, then exit (for the documentation)
    #[arg(long, value_name = "DIR")]
    tour: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Clone, Copy, ValueEnum)]
enum ThemeArg {
    Dark,
    Light,
    None,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    /// System 1 answers first; hard questions go to System 2
    Auto,
    /// System 1 only
    Quick,
    /// System 2 only
    Thorough,
}

#[derive(Subcommand)]
enum Cmd {
    /// Ask one question and print the answer (for scripts and pipes)
    Ask {
        /// The question. Use - or leave it out to read it from standard input
        question: Option<String>,
        /// Print every step of the answer as one line of JSON
        #[arg(long)]
        json: bool,
        /// Print the words as they are written, also when the output is a pipe
        #[arg(long)]
        stream: bool,
        /// Who answers
        #[arg(long, value_enum, default_value = "auto")]
        mode: ModeArg,
        /// Answer from this knowledge base (name or id)
        #[arg(long, value_name = "NAME")]
        kb: Option<String>,
        /// Continue this chat (its id)
        #[arg(long, value_name = "ID")]
        conversation: Option<String>,
        /// Keep the question and answer as a chat
        #[arg(long)]
        save: bool,
        /// Print the answer only, no notes
        #[arg(long, short)]
        quiet: bool,
    },
    /// Say whether the gateway and the models are running
    Status {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    let cli = Cli::parse();
    let explicit = cli.theme.map(|t| match t {
        ThemeArg::Dark => "dark",
        ThemeArg::Light => "light",
        ThemeArg::None => "none",
    });
    let theme = ThemeName::resolve(explicit, std::env::var("NO_COLOR").ok().as_deref());

    if let Some(dir) = cli.tour {
        match nafs_tui::tour::write(&dir) {
            Ok(n) => println!("Wrote {n} screens to {}", dir.display()),
            Err(e) => {
                eprintln!("nafs: could not write the tour: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let code = match cli.command {
        None => match runtime::run(Options {
            url: cli.url,
            token: cli.token,
            theme,
            mouse: !cli.no_mouse,
        })
        .await
        {
            Ok(()) => 0,
            Err(e) => {
                runtime::restore_terminal();
                eprintln!("nafs: {e}");
                1
            }
        },
        Some(Cmd::Ask {
            question,
            json,
            stream,
            mode,
            kb,
            conversation,
            save,
            quiet,
        }) => {
            let question = match question.as_deref() {
                Some("-") | None => {
                    if question.is_none() && std::io::stdin().is_terminal() {
                        eprintln!(
                            "nafs: give a question, for example: nafs ask \"What is a gate?\""
                        );
                        std::process::exit(1);
                    }
                    let mut s = String::new();
                    if let Err(e) = std::io::stdin().read_to_string(&mut s) {
                        eprintln!("nafs: could not read the question from standard input: {e}");
                        std::process::exit(1);
                    }
                    s
                }
                Some(q) => q.to_string(),
            };
            if question.trim().is_empty() {
                eprintln!("nafs: the question is empty.");
                std::process::exit(1);
            }
            let client = Client::new(&cli.url, cli.token);
            let opts = AskOptions {
                question: question.trim().to_string(),
                json,
                live: stream || std::io::stdout().is_terminal(),
                force_slow: match mode {
                    ModeArg::Auto => None,
                    ModeArg::Quick => Some(false),
                    ModeArg::Thorough => Some(true),
                },
                kb,
                conversation,
                save,
                quiet,
            };
            ask::ask(
                &client,
                &opts,
                &mut std::io::stdout().lock(),
                &mut std::io::stderr().lock(),
            )
            .await
        }
        Some(Cmd::Status { json }) => {
            let client = Client::new(&cli.url, cli.token);
            ask::status(
                &client,
                json,
                &mut std::io::stdout().lock(),
                &mut std::io::stderr().lock(),
            )
            .await
        }
    };
    std::process::exit(code);
}
