use std::collections::HashSet;

use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;

use crate::ad::{AdMode, run_with_ad_mode_and_inputs, synthesize_symbolic_derivatives};
use crate::lexer;
use crate::parser::{self, FuncDefKind, Program};
use crate::seman;

pub struct ReplSession {
    history: Vec<(Option<String>, String)>,
    mode: AdMode,
}

impl ReplSession {
    pub fn new(mode: AdMode) -> Self {
        Self {
            history: Vec::new(),
            mode,
        }
    }

    pub fn eval_input(&mut self, line: &str) -> Result<Option<String>, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Ok(None);
        }

        if trimmed.starts_with(':') {
            return self.handle_command(trimmed);
        }

        let tokens = lexer::tokenize(trimmed).map_err(|e| e.to_string())?;
        let parsed_as_program = parser::parse(&tokens);

        match parsed_as_program {
            Ok(prog) => self.eval_definitions(trimmed, &prog),
            Err(_) => {
                let expr_tokens =
                    lexer::tokenize(&format!("output = {}", trimmed)).map_err(|e| e.to_string())?;
                let expr_prog = parser::parse(&expr_tokens).map_err(|e| e.to_string())?;
                self.eval_transient_output(&expr_prog)
            }
        }
    }

    fn handle_command(&mut self, cmd: &str) -> Result<Option<String>, String> {
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        match parts[0] {
            ":help" | ":h" => Ok(Some(
                "Commands:\n  <def>               Define or redefine function / trust_me rule\n  <expr>              Evaluate expression (e.g. df(f, x)(3.0))\n  :mode symbolic|dual Switch AD engine\n  :defs               List active definitions in session\n  :hir                Show current lowered HIR\n  :derivs             Show DerivativeTable\n  :reset              Clear session definitions\n  :quit               Exit REPL"
                    .to_string(),
            )),
            ":mode" => match parts.get(1).copied() {
                Some("symbolic") => {
                    self.mode = AdMode::Symbolic;
                    Ok(Some("AD mode set to Symbolic".to_string()))
                }
                Some("dual") => {
                    self.mode = AdMode::Dual;
                    Ok(Some("AD mode set to Dual".to_string()))
                }
                _ => Err("Usage: :mode symbolic | dual".to_string()),
            },
            ":defs" => {
                if self.history.is_empty() {
                    Ok(Some("(no active definitions)".to_string()))
                } else {
                    let lines: Vec<&str> = self.history.iter().map(|(_, src)| src.as_str()).collect();
                    Ok(Some(lines.join("\n")))
                }
            }
            ":hir" => {
                let mut hir = self.build_hir(None)?;
                synthesize_symbolic_derivatives(&mut hir, self.mode);
                Ok(Some(format!("{:#?}", hir.defs)))
            }
            ":derivs" => {
                let hir = self.build_hir(None)?;
                let mut lines = Vec::new();
                for entry in hir.derivatives.all_entries() {
                    let target_name = &hir.symbols.get_symbol(entry.target).name;
                    let deriv_name = &hir.symbols.get_symbol(entry.deriv_symbol).name;
                    lines.push(format!(
                        "df({}, {}) -> {} ({:?})",
                        target_name, entry.wrt, deriv_name, entry.origin
                    ));
                }
                if lines.is_empty() {
                    Ok(Some("(no derivatives registered yet)".to_string()))
                } else {
                    Ok(Some(lines.join("\n")))
                }
            }
            ":reset" => {
                self.history.clear();
                Ok(Some("Session cleared.".to_string()))
            }
            ":quit" | ":exit" | ":q" => std::process::exit(0),
            other => Err(format!("Unknown command '{}'. Type :help for commands.", other)),
        }
    }

    fn eval_definitions(&mut self, raw: &str, prog: &Program) -> Result<Option<String>, String> {
        let has_output = prog.defs.iter().any(|d| match &d.kind {
            FuncDefKind::Function { name, .. } => name == "output",
            FuncDefKind::TrustMeDeriv { .. } => false,
        });

        let defined_keys: HashSet<String> = prog
            .defs
            .iter()
            .filter_map(|d| match &d.kind {
                FuncDefKind::Function { name, .. } if name != "output" => {
                    Some(format!("fn:{}", name))
                }
                FuncDefKind::TrustMeDeriv { target, wrt, .. } => {
                    Some(format!("trust:{}:{}", target, wrt))
                }
                _ => None,
            })
            .collect();

        let mut candidate_history: Vec<(Option<String>, String)> = self
            .history
            .iter()
            .filter(|(key, _)| match key {
                Some(k) => !defined_keys.contains(k),
                None => true,
            })
            .cloned()
            .collect();

        let entry_key = if defined_keys.len() == 1 {
            defined_keys.into_iter().next()
        } else {
            None
        };
        candidate_history.push((entry_key, raw.to_string()));

        let combined = candidate_history
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let tokens = lexer::tokenize(&combined).map_err(|e| e.to_string())?;
        let full_prog = parser::parse(&tokens).map_err(|e| e.to_string())?;
        let hir = seman::analyze(&full_prog).map_err(|e| e.to_string())?;

        if has_output {
            let _ = run_with_ad_mode_and_inputs(&hir, self.mode, std::iter::empty())
                .map_err(|e| e.to_string())?;
        } else {
            self.history = candidate_history;
        }

        Ok(None)
    }

    fn eval_transient_output(&self, expr_prog: &Program) -> Result<Option<String>, String> {
        let mut combined_defs = Vec::new();
        if !self.history.is_empty() {
            let hist_src = self
                .history
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let hist_tokens = lexer::tokenize(&hist_src).map_err(|e| e.to_string())?;
            let hist_prog = parser::parse(&hist_tokens).map_err(|e| e.to_string())?;
            combined_defs.extend(hist_prog.defs);
        }
        combined_defs.extend(expr_prog.defs.clone());

        let merged = Program {
            defs: combined_defs,
            span: expr_prog.span,
        };

        let hir = seman::analyze(&merged).map_err(|e| e.to_string())?;
        let _ = run_with_ad_mode_and_inputs(&hir, self.mode, std::iter::empty())
            .map_err(|e| e.to_string())?;
        Ok(None)
    }

    fn build_hir(&self, extra: Option<&str>) -> Result<seman::HirProgram, String> {
        let mut parts: Vec<String> = self.history.iter().map(|(_, s)| s.clone()).collect();
        if let Some(e) = extra {
            parts.push(e.to_string());
        }
        if parts.is_empty() {
            parts.push("_dummy = 0".to_string());
        }
        let src = parts.join("\n");
        let tokens = lexer::tokenize(&src).map_err(|e| e.to_string())?;
        let prog = parser::parse(&tokens).map_err(|e| e.to_string())?;
        seman::analyze(&prog).map_err(|e| e.to_string())
    }
}

pub fn run_repl(initial_mode: AdMode) {
    println!(
        "Shisui REPL (AD mode: {:?}). Type :help for commands, :quit or Ctrl-D to exit.",
        initial_mode
    );
    let mut session = ReplSession::new(initial_mode);
    let mut rl = DefaultEditor::new().expect("failed to initialize line editor");
    let history_path = std::env::var("HOME")
        .ok()
        .map(|h| format!("{}/.shisui_history", h));
    if let Some(ref path) = history_path {
        let _ = rl.load_history(path);
    }

    loop {
        match rl.readline("shisui> ") {
            Ok(line) => {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    let _ = rl.add_history_entry(trimmed);
                }
                match session.eval_input(&line) {
                    Ok(Some(msg)) => println!("{}", msg),
                    Ok(None) => {}
                    Err(err) => eprintln!("{}", err),
                }
            }
            Err(ReadlineError::Interrupted) => {
                println!("^C");
            }
            Err(ReadlineError::Eof) => {
                break;
            }
            Err(err) => {
                eprintln!("Readline error: {}", err);
                break;
            }
        }
    }

    if let Some(ref path) = history_path {
        let _ = rl.save_history(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repl_persists_and_redefines_functions() {
        let mut repl = ReplSession::new(AdMode::Symbolic);
        assert!(repl.eval_input("f(x) = x^3 + 2.0 * x").unwrap().is_none());
        assert!(repl.eval_input("df(f, x)(2.0)").unwrap().is_none());
        assert!(repl.eval_input("f(x, y) = x + y").unwrap().is_none());
        assert!(repl.eval_input("f(3.0, 4.0)").unwrap().is_none());
        assert!(
            repl.eval_input(":mode dual")
                .unwrap()
                .unwrap()
                .contains("Dual")
        );
    }
}
