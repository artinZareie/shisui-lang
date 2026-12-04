use std::env;
use std::fs;
use std::process;

use shisui::ad::{self, AdMode};
use shisui::lexer;
use shisui::parser;
use shisui::repl;
use shisui::seman;

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut path: Option<String> = None;
    let mut mode = AdMode::Symbolic;
    let mut dump_hir = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--ad" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("Expected 'symbolic' or 'dual' after --ad");
                    process::exit(1);
                }
                mode = match args[i].as_str() {
                    "symbolic" => AdMode::Symbolic,
                    "dual" => AdMode::Dual,
                    other => {
                        eprintln!("Unknown AD mode '{}'; expected 'symbolic' or 'dual'", other);
                        process::exit(1);
                    }
                };
            }
            arg if arg.starts_with("--ad=") => {
                let val = &arg["--ad=".len()..];
                mode = match val {
                    "symbolic" => AdMode::Symbolic,
                    "dual" => AdMode::Dual,
                    other => {
                        eprintln!("Unknown AD mode '{}'; expected 'symbolic' or 'dual'", other);
                        process::exit(1);
                    }
                };
            }
            "--dump-hir" => {
                dump_hir = true;
            }
            arg if arg.starts_with('-') => {
                eprintln!("Unknown flag '{}'", arg);
                process::exit(1);
            }
            file_arg => {
                path = Some(file_arg.to_string());
            }
        }
        i += 1;
    }

    let Some(path) = path else {
        repl::run_repl(mode);
        return;
    };

    let source = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("Failed to read '{}': {}", path, err);
            process::exit(1);
        }
    };

    match lexer::tokenize(&source) {
        Ok(tokens) => match parser::parse(&tokens) {
            Ok(program) => match seman::analyze(&program) {
                Ok(mut hir) => {
                    if dump_hir {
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