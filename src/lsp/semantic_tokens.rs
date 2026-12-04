use tower_lsp::lsp_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokensLegend,
};

use crate::lexer::{Token, TokenKind};
use crate::seman::{HirProgram, SymbolKind};

use super::util::byte_offset_to_position;

pub const LEGEND_TYPES: &[SemanticTokenType] = &[
    SemanticTokenType::KEYWORD,
    SemanticTokenType::FUNCTION,
    SemanticTokenType::PARAMETER,
    SemanticTokenType::VARIABLE,
    SemanticTokenType::NUMBER,
    SemanticTokenType::OPERATOR,
    SemanticTokenType::COMMENT,
    SemanticTokenType::DECORATOR,
];

pub const LEGEND_MODIFIERS: &[SemanticTokenModifier] = &[
    SemanticTokenModifier::DECLARATION,
    SemanticTokenModifier::DEFAULT_LIBRARY,
    SemanticTokenModifier::READONLY,
];

const IDX_KEYWORD: u32 = 0;
const IDX_FUNCTION: u32 = 1;
const IDX_PARAMETER: u32 = 2;
const IDX_VARIABLE: u32 = 3;
const IDX_NUMBER: u32 = 4;
const IDX_OPERATOR: u32 = 5;
const IDX_COMMENT: u32 = 6;
const IDX_DECORATOR: u32 = 7;

const MOD_DECLARATION: u32 = 1 << 0;
const MOD_DEFAULT_LIBRARY: u32 = 1 << 1;
const MOD_READONLY: u32 = 1 << 2;

struct RawSpanToken {
    line: u32,
    start_char: u32,
    length: u32,
    token_type: u32,
    modifiers: u32,
}

pub fn semantic_tokens_legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: LEGEND_TYPES.to_vec(),
        token_modifiers: LEGEND_MODIFIERS.to_vec(),
    }
}

pub fn build_semantic_tokens(
    text: &str,
    tokens: &[Token],
    hir: Option<&HirProgram>,
) -> Vec<SemanticToken> {
    let mut raw = Vec::new();
    let mut in_specifier = false;

    for (idx, tok) in tokens.iter().enumerate() {
        if tok.kind == TokenKind::Eof {
            break;
        }

        let start = byte_offset_to_position(text, tok.span.start);
        let end = byte_offset_to_position(text, tok.span.end);
        if start.line != end.line || end.character <= start.character {
            continue;
        }
        let length = end.character - start.character;

        match &tok.kind {
            TokenKind::LBracketBracket => {
                in_specifier = true;
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type: IDX_DECORATOR,
                    modifiers: 0,
                });
            }
            TokenKind::RBracketBracket => {
                in_specifier = false;
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type: IDX_DECORATOR,
                    modifiers: 0,
                });
            }
            TokenKind::TrustMe
            | TokenKind::Df
            | TokenKind::Let
            | TokenKind::In
            | TokenKind::If
            | TokenKind::Then
            | TokenKind::Else => {
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type: IDX_KEYWORD,
                    modifiers: 0,
                });
            }
            TokenKind::IntLit(_) | TokenKind::FloatLit(_) => {
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type: IDX_NUMBER,
                    modifiers: 0,
                });
            }
            TokenKind::Assign
            | TokenKind::OrOr
            | TokenKind::AndAnd
            | TokenKind::EqEq
            | TokenKind::NotEq
            | TokenKind::Lt
            | TokenKind::LtEq
            | TokenKind::Gt
            | TokenKind::GtEq
            | TokenKind::Bang
            | TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Caret => {
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type: IDX_OPERATOR,
                    modifiers: 0,
                });
            }
            TokenKind::Ident(name) => {
                if in_specifier {
                    raw.push(RawSpanToken {
                        line: start.line,
                        start_char: start.character,
                        length,
                        token_type: IDX_DECORATOR,
                        modifiers: 0,
                    });
                    continue;
                }

                let next_is_lparen = tokens
                    .get(idx + 1)
                    .map(|t| t.kind == TokenKind::LParen)
                    .unwrap_or(false);

                let (token_type, modifiers) = classify_ident(name, tok, next_is_lparen, hir);
                raw.push(RawSpanToken {
                    line: start.line,
                    start_char: start.character,
                    length,
                    token_type,
                    modifiers,
                });
            }
            _ => {}
        }
    }

    collect_comment_tokens(text, &mut raw);

    raw.sort_by_key(|t| (t.line, t.start_char));

    let mut encoded = Vec::with_capacity(raw.len());
    let mut prev_line = 0u32;
    let mut prev_start = 0u32;

    for item in raw {
        let delta_line = item.line - prev_line;
        let delta_start = if delta_line == 0 {
            item.start_char - prev_start
        } else {
            item.start_char
        };
        encoded.push(SemanticToken {
            delta_line,
            delta_start,
            length: item.length,
            token_type: item.token_type,
            token_modifiers_bitset: item.modifiers,
        });
        prev_line = item.line;
        prev_start = item.start_char;
    }

    encoded
}

fn classify_ident(
    name: &str,
    tok: &Token,
    next_is_lparen: bool,
    hir: Option<&HirProgram>,
) -> (u32, u32) {
    if matches!(name, "input" | "output") {
        return (IDX_KEYWORD, MOD_DEFAULT_LIBRARY);
    }

    if let Some(h) = hir {
        let matching: Vec<_> = h
            .symbols
            .all_symbols()
            .iter()
            .filter(|s| s.name == name)
            .collect();

        let sym = matching
            .iter()
            .find(|s| s.def_span == Some(tok.span))
            .or_else(|| matching.last())
            .copied();

        if let Some(s) = sym {
            let is_decl = s.def_span == Some(tok.span);
            let decl_mod = if is_decl { MOD_DECLARATION } else { 0 };
            return match s.kind {
                SymbolKind::Builtin => (IDX_FUNCTION, MOD_DEFAULT_LIBRARY),
                SymbolKind::Function | SymbolKind::SyntheticDeriv => {
                    if s.arity == 0 && !next_is_lparen {
                        (IDX_VARIABLE, MOD_READONLY | decl_mod)
                    } else {
                        (IDX_FUNCTION, decl_mod)
                    }
                }
                SymbolKind::Parameter | SymbolKind::DerivVar => {
                    (IDX_PARAMETER, MOD_READONLY | decl_mod)
                }
                SymbolKind::LetBinding => {
                    if s.arity > 0 || next_is_lparen {
                        (IDX_FUNCTION, decl_mod)
                    } else {
                        (IDX_VARIABLE, MOD_READONLY | decl_mod)
                    }
                }
            };
        }
    }

    if matches!(
        name,
        "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "exp" | "ln" | "abs" | "sqrt"
    ) {
        return (IDX_FUNCTION, MOD_DEFAULT_LIBRARY);
    }

    if next_is_lparen {
        (IDX_FUNCTION, 0)
    } else {
        (IDX_VARIABLE, 0)
    }
}

fn collect_comment_tokens(text: &str, out: &mut Vec<RawSpanToken>) {
    for (line_idx, line_str) in text.lines().enumerate() {
        if let Some(byte_pos) = line_str.find('#') {
            let start_char = line_str[..byte_pos].encode_utf16().count() as u32;
            let length = line_str[byte_pos..].encode_utf16().count() as u32;
            if length > 0 {
                out.push(RawSpanToken {
                    line: line_idx as u32,
                    start_char,
                    length,
                    token_type: IDX_COMMENT,
                    modifiers: 0,
                });
            }
        }
    }
}