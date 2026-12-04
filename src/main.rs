use std::env;
use std::fs;
use std::process;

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
                    println!("=== Symbol Table ===");
                    for sym in hir.symbols.all_symbols() {
                        if sym.id.0 == 1 || sym.id.0 >= 12 {
                            println!(
                                "  #{:<2} {:<16} | kind: {:?} | scope: {:?} | type: {}",
                                sym.id.0, sym.name, sym.kind, sym.scope, sym.ty
                            );
                        }
                    }
                    println!("\n=== Derivative Table ===");
                    for entry in hir.derivatives.all_entries() {
                        let target_name = &hir.symbols.get_symbol(entry.target).name;
                        let deriv_name = &hir.symbols.get_symbol(entry.deriv_symbol).name;
                        println!(
                            "  df({}, {}) -> {} (#{}) | origin: {:?}",
                            target_name, entry.wrt, deriv_name, entry.deriv_symbol.0, entry.origin
                        );
                    }
                    println!("\n=== Enriched HIR ===");
                    println!("{:#?}", hir.defs);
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