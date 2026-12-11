//! `cargo acyclic`: modules and items do not depend on each other in a cycle, no module calls its ancestors' free
//! functions, and modules use only the layers before their own.
//!
//! The edges come from rust-analyzer's [SCIP](https://github.com/sourcegraph/scip) index of each crate's
//! library, or its binary if it has none, with every feature and without tests. A module uses what its items name,
//! function bodies included; an item uses what its signatures and fields name, so that a type and a function it
//! returns may call each other. A method, field or variant counts as its type. A module may use its ancestors' types,
//! but not call their free functions: a helper that a parent and its children share goes in a module of its own.
//! `[workspace.metadata.acyclic]` allows cycles and declares layers: see [`config`].
//!
//! Needs `rust-analyzer` (`rustup component add rust-analyzer`). `cargo acyclic mermaid [<module>...]` prints only the
//! module graph, or the parts below the `<module>`s, as a Mermaid flowchart, the problems in bold red. It exits as the
//! check does.

mod check;
mod config;
mod edge;
mod graph;
mod layers;
mod mermaid;
mod scip;
mod source;
mod symbol;

use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;

use self::check::Mode;

/// As `cargo acyclic`, cargo runs `cargo-acyclic acyclic`.
#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo")]
enum Cargo {
    Acyclic(Acyclic),
}

/// Checks that the modules of a Rust workspace have no cycles, no calls up and their layers in order.
#[derive(clap::Args)]
#[command(version)]
struct Acyclic {
    /// Without one, the check.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Prints only the module graph as a Mermaid flowchart, problems in bold red, or the parts below the modules given.
    Mermaid {
        /// Such as `shop::cart`, or a crate's name for the whole crate.
        modules: Vec<String>,
    },
}

/// Exits with 0 if the check finds nothing, 1 if it finds something, 2 if it cannot tell, as for settings that do not
/// parse or arguments clap rejects.
fn main() -> ExitCode {
    let Cargo::Acyclic(args) = Cargo::parse();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &Acyclic) -> Result<bool> {
    match &args.command {
        None => check::check(&Mode::Check),
        Some(Command::Mermaid { modules }) => {
            check::check(&Mode::Mermaid(&modules.iter().map(String::as_str).collect::<Vec<_>>()))
        }
    }
}
