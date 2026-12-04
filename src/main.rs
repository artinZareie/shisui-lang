use std::fs;
use std::path::PathBuf;
use std::process;

use clap::{Parser, ValueEnum};

use shisui::ad::{self, AdMode};
use shisui::lexer;
use shisui::parser;
use shisui::repl;
use shisui::seman;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliAdMode {
    Symbolic,
    Dual,
}

impl From<CliAdMode> for AdMode {
    fn from(m: CliAdMode) -> Self {
        match m {
            CliAdMode::Symbolic => AdMode::Symbolic,
            CliAdMode::Dual => AdMode::Dual,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "shisui",
    version,
    about = "Shisui compiler, symbolic & dual-number automatic differentiation engine, and interactive REPL"
)]
struct Cli {
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,

    #[arg(long, value_enum, default_value_t = CliAdMode::Symbolic)]
    ad: CliAdMode,

    #[arg(long)]
    dump_hir: bool,
}

fn main() {
    let cli = Cli::parse();
    let mode: AdMode = cli.ad.into();

    let Some(path) = cli.file else {
        repl::run_repl(mode);
        return;
    };

    let source = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("Failed to read '{}': {}", path.display(), err);
            process::exit(1);
        }
    };

    match lexer::tokenize(&source) {
        Ok(tokens) => match parser::parse(&tokens) {
            Ok(program) => match seman::analyze(&program) {
                Ok(mut hir) => {
                    if cli.dump_hir {
                        ad::synthesize_symbolic_derivatives(&mut hir, mode);
                        println!("{:#?}", hir.defs);
                    }
                    if let Err(err) = ad::run_with_ad_mode(&hir, mode) {
                        eprintln!("{}", err);
                        process::exit(1);
                    }
                }
                Err(err) => {
                    eprintln!("{}", err);
                    process::exit(1);
                }
            },
            Err(err) => {
                eprintln!("{}", err);
                process::exit(1);
            }
        },
        Err(err) => {
            eprintln!("{}", err);
            process::exit(1);
        }
    }
}
