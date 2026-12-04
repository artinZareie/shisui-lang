use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tokio::sync::RwLock;
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::*;
use tower_lsp::Client;
use tower_lsp::LanguageServer;

use crate::ad::{synthesize_symbolic_derivatives, AdMode};
use crate::lexer::{self, Token, TokenKind};
use crate::parser::{self, FuncDefKind, Program};
use crate::seman::{self, FuncBodyKind, HirProgram};

use super::inlay::collect_program_inlay_hints;
use super::semantic_tokens::{build_semantic_tokens, semantic_tokens_legend};
use super::util::{pretty_hir_block, span_to_range, token_at_position};

#[derive(Debug, Clone)]
pub struct DocumentState {
    pub text: String,
    pub tokens: Vec<Token>,
    pub ast: Option<Program>,
    pub hir: Option<HirProgram>,
}

pub struct ShisuiBackend {
    client: Client,
    docs: Arc<RwLock<HashMap<Url, DocumentState>>>,
}

impl ShisuiBackend {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            docs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    async fn analyze_and_publish(&self, uri: Url, text: String) {
        let mut diagnostics = Vec::new();
        let mut tokens = Vec::new();
        let mut ast_opt = None;
        let mut hir_opt = None;

        match lexer::tokenize(&text) {
            Err(lex_err) => {
                diagnostics.push(Diagnostic {
                    range: span_to_range(&text, lex_err.span),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("shisui".to_string()),
                    message: lex_err.to_string(),
                    ..Default::default()
                });
            }
            Ok(toks) => {
                tokens = toks.clone();
                match parser::parse(&toks) {
                    Err(parse_err) => {
                        diagnostics.push(Diagnostic {
                            range: span_to_range(&text, parse_err.span),
                            severity: Some(DiagnosticSeverity::ERROR),
                            source: Some("shisui".to_string()),
                            message: parse_err.to_string(),
                            ..Default::default()
                        });
                    }
                    Ok(program) => {
                        ast_opt = Some(program.clone());
                        match seman::analyze(&program) {
                            Err(sem_err) => {
                                diagnostics.push(Diagnostic {
                                    range: span_to_range(&text, sem_err.span),
                                    severity: Some(DiagnosticSeverity::ERROR),
                                    source: Some("shisui".to_string()),
                                    message: sem_err.to_string(),
                                    ..Default::default()
                                });
                            }
                            Ok(mut hir) => {
                                synthesize_symbolic_derivatives(&mut hir, AdMode::Symbolic);
                                hir_opt = Some(hir);
                            }
                        }
                    }
                }
            }
        }

        {
            let mut map = self.docs.write().await;
            map.insert(
                uri.clone(),
                DocumentState {
                    text,
                    tokens,
                    ast: ast_opt,
                    hir: hir_opt,
                },
            );
        }

        self.client
            .publish_diagnostics(uri, diagnostics, None)
            .await;
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for ShisuiBackend {
    async fn initialize(&self, _: InitializeParams) -> Result<InitializeResult> {
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "shisui-lsp".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                rename_provider: Some(OneOf::Right(RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: Default::default(),
                })),
                inlay_hint_provider: Some(OneOf::Left(true)),
                semantic_tokens_provider: Some(
                    SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            legend: semantic_tokens_legend(),
                            full: Some(SemanticTokensFullOptions::Bool(true)),
                            range: None,
                            ..Default::default()
                        },
                    ),
                ),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        self.client
            .log_message(
                MessageType::INFO,
                "shisui-lsp initialized with semantic tokens and inlay hints",
            )
            .await;
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        self.analyze_and_publish(params.text_document.uri, params.text_document.text)
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        if let Some(change) = params.content_changes.into_iter().last() {
            self.analyze_and_publish(params.text_document.uri, change.text)
                .await;
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let mut map = self.docs.write().await;
        map.remove(&params.text_document.uri);
    }

    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        let uri = &params.text_document.uri;
        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };

        let data = build_semantic_tokens(&doc.text, &doc.tokens, doc.hir.as_ref());
        Ok(Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: None,
            data,
        })))
    }

    async fn inlay_hint(&self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>> {
        let uri = &params.text_document.uri;
        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let (Some(ast), Some(hir)) = (&doc.ast, &doc.hir) else {
            return Ok(None);
        };

        let mut hints = Vec::new();
        collect_program_inlay_hints(&doc.text, &doc.tokens, ast, hir, &mut hints);

        let req_range = params.range;
        hints.retain(|h| {
            (h.position.line > req_range.start.line
                || (h.position.line == req_range.start.line
                    && h.position.character >= req_range.start.character))
                && (h.position.line < req_range.end.line
                    || (h.position.line == req_range.end.line
                        && h.position.character <= req_range.end.character))
        });

        Ok(Some(hints))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        let uri = &params.text_document.uri;
        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let (Some(ast), Some(hir)) = (&doc.ast, &doc.hir) else {
            return Ok(None);
        };

        let mut symbols = Vec::new();
        for def in &ast.defs {
            let full_range = span_to_range(&doc.text, def.span);
            match &def.kind {
                FuncDefKind::Function { name, params, .. } => {
                    let ty_str = hir
                        .symbols
                        .all_symbols()
                        .iter()
                        .find(|s| s.name == *name && s.def_span == Some(def.span))
                        .or_else(|| hir.symbols.resolve(hir.top_scope, name))
                        .map(|s| s.ty.to_string())
                        .unwrap_or_default();

                    let kind = if params.is_empty() {
                        tower_lsp::lsp_types::SymbolKind::CONSTANT
                    } else {
                        tower_lsp::lsp_types::SymbolKind::FUNCTION
                    };

                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: name.clone(),
                        detail: Some(ty_str),
                        kind,
                        tags: None,
                        deprecated: None,
                        range: full_range,
                        selection_range: full_range,
                        children: None,
                    });
                }
                FuncDefKind::TrustMeDeriv { target, wrt, .. } => {
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: format!("trust_me df({}, {})", target, wrt),
                        detail: Some("derivative axiom".to_string()),
                        kind: tower_lsp::lsp_types::SymbolKind::OPERATOR,
                        tags: None,
                        deprecated: None,
                        range: full_range,
                        selection_range: full_range,
                        children: None,
                    });
                }
            }
        }

        Ok(Some(DocumentSymbolResponse::Nested(symbols)))
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;

        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let Some(tok) = token_at_position(&doc.text, &doc.tokens, pos) else {
            return Ok(None);
        };
        let TokenKind::Ident(target_name) = &tok.kind else {
            return Ok(None);
        };

        let locs: Vec<Location> = doc
            .tokens
            .iter()
            .filter(|t| matches!(&t.kind, TokenKind::Ident(n) if n == target_name))
            .map(|t| Location {
                uri: uri.clone(),
                range: span_to_range(&doc.text, t.span),
            })
            .collect();

        Ok(Some(locs))
    }

    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        let uri = &params.text_document.uri;
        let pos = params.position;

        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let Some(tok) = token_at_position(&doc.text, &doc.tokens, pos) else {
            return Ok(None);
        };
        let TokenKind::Ident(name) = &tok.kind else {
            return Ok(None);
        };

        if matches!(
            name.as_str(),
            "input"
                | "output"
                | "sin"
                | "cos"
                | "tan"
                | "asin"
                | "acos"
                | "atan"
                | "exp"
                | "ln"
                | "abs"
                | "sqrt"
        ) {
            return Ok(None);
        }

        Ok(Some(PrepareRenameResponse::Range(span_to_range(
            &doc.text, tok.span,
        ))))
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let new_name = params.new_name;

        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let Some(tok) = token_at_position(&doc.text, &doc.tokens, pos) else {
            return Ok(None);
        };
        let TokenKind::Ident(old_name) = &tok.kind else {
            return Ok(None);
        };

        let edits: Vec<TextEdit> = doc
            .tokens
            .iter()
            .filter(|t| matches!(&t.kind, TokenKind::Ident(n) if n == old_name))
            .map(|t| TextEdit {
                range: span_to_range(&doc.text, t.span),
                new_text: new_name.clone(),
            })
            .collect();

        let mut changes = HashMap::new();
        changes.insert(uri.clone(), edits);
        Ok(Some(WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        }))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;

        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };

        let Some(tok) = token_at_position(&doc.text, &doc.tokens, pos) else {
            return Ok(None);
        };

        let ident_name = match &tok.kind {
            TokenKind::Ident(name) => name.clone(),
            TokenKind::Df => {
                return Ok(Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: "```shisui\ndf(expr, wrt)\n```\nFirst-class automatic differentiation operator.".to_string(),
                    }),
                    range: Some(span_to_range(&doc.text, tok.span)),
                }));
            }
            TokenKind::TrustMe => {
                return Ok(Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: "```shisui\ntrust_me df(fn, x) = <block>\n```\nDeclares a custom analytical derivative axiom.".to_string(),
                    }),
                    range: Some(span_to_range(&doc.text, tok.span)),
                }));
            }
            _ => return Ok(None),
        };

        let Some(hir) = &doc.hir else {
            return Ok(None);
        };

        let matching_syms: Vec<_> = hir
            .symbols
            .all_symbols()
            .iter()
            .filter(|s| s.name == ident_name)
            .collect();

        let sym = matching_syms
            .iter()
            .find(|s| s.def_span == Some(tok.span))
            .or_else(|| matching_syms.last())
            .copied();

        let Some(sym) = sym else {
            return Ok(None);
        };

        let kind_label = match sym.kind {
            seman::SymbolKind::Function => "function",
            seman::SymbolKind::Parameter => "parameter",
            seman::SymbolKind::LetBinding => "let binding",
            seman::SymbolKind::Builtin => "builtin",
            seman::SymbolKind::SyntheticDeriv => "synthesized derivative",
            seman::SymbolKind::DerivVar => "differentiation variable",
        };

        let mut md = format!(
            "```shisui\n{} : {}\n```\n*Kind:* `{}` (arity `{}`)",
            sym.name, sym.ty, kind_label, sym.arity
        );

        if !sym.specifiers.is_empty() {
            md.push_str(&format!("\n*Specifiers:* `[[{}]]`", sym.specifiers.join(", ")));
        }

        let derivs: Vec<String> = hir
            .derivatives
            .all_entries()
            .filter(|e| e.target == sym.id)
            .map(|e| {
                let d_sym = hir.symbols.get_symbol(e.deriv_symbol);
                let body_preview = hir
                    .defs
                    .iter()
                    .find(|d| d.symbol == e.deriv_symbol)
                    .and_then(|d| match &d.body {
                        FuncBodyKind::Explicit(blk) => {
                            Some(format!(" = `{}`", pretty_hir_block(hir, blk)))
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                format!(
                    "`df({}, {})` → `{}`{}",
                    sym.name, e.wrt, d_sym.name, body_preview
                )
            })
            .collect();

        if !derivs.is_empty() {
            md.push_str(&format!(
                "\n\n**Synthesized Derivatives:**\n- {}",
                derivs.join("\n- ")
            ));
        }

        Ok(Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: md,
            }),
            range: Some(span_to_range(&doc.text, tok.span)),
        }))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;

        let map = self.docs.read().await;
        let Some(doc) = map.get(uri) else {
            return Ok(None);
        };
        let Some(hir) = &doc.hir else {
            return Ok(None);
        };
        let Some(tok) = token_at_position(&doc.text, &doc.tokens, pos) else {
            return Ok(None);
        };

        let TokenKind::Ident(ident_name) = &tok.kind else {
            return Ok(None);
        };

        let target_sym = hir
            .symbols
            .all_symbols()
            .iter()
            .rev()
            .find(|s| s.name == *ident_name && s.def_span.is_some());

        let Some(sym) = target_sym else {
            return Ok(None);
        };
        let Some(def_span) = sym.def_span else {
            return Ok(None);
        };

        Ok(Some(GotoDefinitionResponse::Scalar(Location {
            uri: uri.clone(),
            range: span_to_range(&doc.text, def_span),
        })))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let uri = &params.text_document_position.text_document.uri;
        let mut items = Vec::new();

        for kw in [
            "let", "in", "if", "then", "else", "df", "trust_me", "input", "output",
        ] {
            items.push(CompletionItem {
                label: kw.to_string(),
                kind: Some(CompletionItemKind::KEYWORD),
                ..Default::default()
            });
        }

        let map = self.docs.read().await;
        if let Some(doc) = map.get(uri) {
            if let Some(hir) = &doc.hir {
                let mut seen = HashSet::new();
                for sym in hir.symbols.all_symbols() {
                    if sym.name.starts_with('$') || !seen.insert(sym.name.clone()) {
                        continue;
                    }
                    let kind = match sym.kind {
                        seman::SymbolKind::Function | seman::SymbolKind::Builtin => {
                            CompletionItemKind::FUNCTION
                        }
                        seman::SymbolKind::Parameter | seman::SymbolKind::LetBinding => {
                            CompletionItemKind::VARIABLE
                        }
                        _ => CompletionItemKind::TEXT,
                    };
                    items.push(CompletionItem {
                        label: sym.name.clone(),
                        kind: Some(kind),
                        detail: Some(sym.ty.to_string()),
                        ..Default::default()
                    });
                }
            }
        }

        Ok(Some(CompletionResponse::Array(items)))
    }
}