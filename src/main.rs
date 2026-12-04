use std::env;
use std::fs;
use std::process;

use shisui::ad;
use shisui::lexer;
use shisui::parser;
use shisui::seman;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: {} <file.shi>", args[0]);
        process::exit(1);
    }

    let path = &args[1];
    let source = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("Failed to read '{}': {}", path, err);
            process::exit(1);
        }
    };

    match lexer::tokenize(&source) {
        Ok(tokens) => match parser::parse(&tokens) {
            Ok(program) => match seman::analyze(&program) {
                Ok(hir) => {
                    if let Err(err) = ad::run_with_ad(&hir) {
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