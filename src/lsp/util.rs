use tower_lsp::lsp_types::{Position, Range};

use crate::lexer::{Span, Token, TokenKind};
use crate::parser::{BinaryOp, UnaryOp};
use crate::seman::{HirBlock, HirExpr, HirExprKind, HirProgram};

pub fn pretty_hir_block(hir: &HirProgram, block: &HirBlock) -> String {
    match block {
        HirBlock::Let { body, .. } => format!("let ... in {}", pretty_hir_block(hir, body)),
        HirBlock::Expr(expr) => pretty_hir_expr(hir, expr),
    }
}

pub fn pretty_hir_expr(hir: &HirProgram, expr: &HirExpr) -> String {
    match &expr.kind {
        HirExprKind::IntLit(i) => i.to_string(),
        HirExprKind::FloatLit(f) => {
            if f.fract() == 0.0 {
                format!("{:.1}", f)
            } else {
                f.to_string()
            }
        }
        HirExprKind::SymbolRef(id) => hir.symbols.get_symbol(*id).name.clone(),
        HirExprKind::DerivExpr { expr: inner, wrt } => {
            format!(
                "df({}, {})",
                pretty_hir_expr(hir, inner),
                hir.symbols.get_symbol(*wrt).name
            )
        }
        HirExprKind::Call { callee, args } => {
            let args_s: Vec<String> = args.iter().map(|a| pretty_hir_expr(hir, a)).collect();
            format!("{}({})", pretty_hir_expr(hir, callee), args_s.join(", "))
        }
        HirExprKind::Unary { op, operand } => {
            let op_s = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Pos => "+",
                UnaryOp::Not => "!",
            };
            format!("{}{}", op_s, pretty_hir_expr(hir, operand))
        }
        HirExprKind::Binary { op, left, right } => {
            let op_s = match op {
                BinaryOp::Or => "||",
                BinaryOp::And => "&&",
                BinaryOp::Eq => "==",
                BinaryOp::Neq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Pow => "^",
            };
            format!(
                "({} {} {})",
                pretty_hir_expr(hir, left),
                op_s,
                pretty_hir_expr(hir, right)
            )
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => format!(
            "if {} then {} else {}",
            pretty_hir_expr(hir, cond),
            pretty_hir_block(hir, then_branch),
            pretty_hir_block(hir, else_branch)
        ),
    }
}

pub fn span_to_range(text: &str, span: Span) -> Range {
    let start = byte_offset_to_position(text, span.start);
    let end = byte_offset_to_position(text, span.end.max(span.start));
    Range { start, end }
}

pub fn byte_offset_to_position(text: &str, byte_offset: usize) -> Position {
    let clamped = byte_offset.min(text.len());
    let prefix = &text[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map(|idx| idx + 1).unwrap_or(0);
    let col_utf16 = text[line_start..clamped].encode_utf16().count() as u32;
    Position {
        line,
        character: col_utf16,
    }
}

pub fn position_to_byte_offset(text: &str, pos: Position) -> usize {
    let mut cur_line = 0u32;
    let mut line_start = 0usize;

    for (idx, b) in text.bytes().enumerate() {
        if cur_line == pos.line {
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            line_start = idx + 1;
        }
    }

    if cur_line < pos.line {
        return text.len();
    }

    let line_slice = &text[line_start..];
    let line_end = line_slice.find('\n').unwrap_or(line_slice.len());
    let line_str = &line_slice[..line_end];

    let mut utf16_count = 0u32;
    for (byte_idx, ch) in line_str.char_indices() {
        if utf16_count >= pos.character {
            return line_start + byte_idx;
        }
        utf16_count += ch.len_utf16() as u32;
    }

    line_start + line_end
}

pub fn token_at_position<'a>(text: &str, tokens: &'a [Token], pos: Position) -> Option<&'a Token> {
    let offset = position_to_byte_offset(text, pos);
    tokens
        .iter()
        .find(|t| t.kind != TokenKind::Eof && t.span.start <= offset && offset <= t.span.end)
}
