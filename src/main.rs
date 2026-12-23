use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use soroban_abi_diff::diff::{Severity, diff};
use soroban_abi_diff::report;
use soroban_abi_diff::spec::parse;

/// Compare the contract specs of two compiled Soroban contracts.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Baseline contract (.wasm)
    old: PathBuf,

    /// New contract (.wasm)
    new: PathBuf,

    /// Output format
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Exit with status 2 if any breaking change is found
    #[arg(long)]
    fail_on_breaking: bool,

    /// Also report doc comment changes
    #[arg(long)]
    include_docs: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Json,
    Markdown,
}

fn load(path: &Path) -> Result<soroban_abi_diff::spec::Spec, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            // clap exits 2 on usage errors; keep 2 reserved for breaking changes.
            return if e.use_stderr() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            };
        }
    };

    let (old, new) = match (load(&cli.old), load(&cli.new)) {
        (Ok(old), Ok(new)) => (old, new),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut report = diff(&old, &new);
    if !cli.include_docs {
        report.changes.retain(|c| c.severity != Severity::Doc);
    }
    let (o, n) = (cli.old.display().to_string(), cli.new.display().to_string());
    let rendered = match cli.format {
        Format::Text => report::text(&o, &n, &report, cli.include_docs),
        Format::Json => report::json(&o, &n, &report, cli.include_docs),
        Format::Markdown => report::markdown(&o, &n, &report, cli.include_docs),
    };
    print!("{rendered}");

    if cli.fail_on_breaking && report.has_breaking() {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}
