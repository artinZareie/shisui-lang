use crate::lexer::{Span, Token, TokenKind};

use super::Parser;
use super::ast::{
    BinaryOp, Block, Expr, ExprKind, FuncDef, FuncDefKind, Program, Specifier, UnaryOp,
};
use super::error::ParseError;

pub struct Ll2Parser<'tok> {
    tokens: &'tok [Token],
    pos: usize,
}

impl<'tok> Ll2Parser<'tok> {
    pub fn new(tokens: &'tok [Token]) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek1(&self) -> &'tok Token {
        let idx = self.pos.min(self.tokens.len().saturating_sub(1));
        &self.tokens[idx]
    }

    #[allow(dead_code)]
    fn peek2(&self) -> &'tok Token {
        let idx = (self.pos + 1).min(self.tokens.len().saturating_sub(1));
        &self.tokens[idx]
    }

    fn advance(&mut self) -> &'tok Token {
        let tok = self.peek1();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn span_from(&self, start: Span, end: Span) -> Span {
        Span::new(start.start, end.end, start.line, start.column)
    }

    fn expect_kind(
        &mut self,
        expected_kind: &TokenKind,
        desc: &str,
    ) -> Result<&'tok Token, ParseError> {
        let tok = self.peek1();
        if &tok.kind == expected_kind {
            Ok(self.advance())
        } else {
            Err(ParseError::unexpected(
                desc,
                tok.kind.clone(),
                tok.lexeme.clone(),
                tok.span,
            ))
        }
    }

    fn expect_ident(&mut self, desc: &str) -> Result<(String, Span), ParseError> {
        let tok = self.peek1();
        match &tok.kind {
            TokenKind::Ident(name) => {
                let name = name.clone();
                let span = tok.span;
                self.advance();
                Ok((name, span))
            }
            _ => Err(ParseError::unexpected(
                desc,
                tok.kind.clone(),
                tok.lexeme.clone(),
                tok.span,
            )),
        }
    }

    fn starts_func_def(&self) -> bool {
        matches!(
            self.peek1().kind,
            TokenKind::LBracketBracket | TokenKind::Ident(_) | TokenKind::TrustMe
        )
    }

    fn parse_func_list(&mut self) -> Result<Vec<FuncDef>, ParseError> {
        let mut defs = vec![self.parse_func_def()?];
        while self.starts_func_def() {
            defs.push(self.parse_func_def()?);
        }
        Ok(defs)
    }

    fn parse_func_def(&mut self) -> Result<FuncDef, ParseError> {
        if self.peek1().kind == TokenKind::TrustMe {
            let start = self.advance().span;
            self.expect_kind(&TokenKind::Df, "'df'")?;
            self.expect_kind(&TokenKind::LParen, "'('")?;
            let (target, _) = self.expect_ident("target function identifier")?;
            self.expect_kind(&TokenKind::Comma, "','")?;
            let (wrt, _) = self.expect_ident("differentiation variable identifier")?;
            self.expect_kind(&TokenKind::RParen, "')'")?;
            self.expect_kind(&TokenKind::Assign, "'='")?;
            let body = self.parse_block()?;
            let span = self.span_from(start, body.span());
            return Ok(FuncDef {
                kind: FuncDefKind::TrustMeDeriv { target, wrt, body },
                span,
            });
        }

        let start = self.peek1().span;
        let specifiers = self.parse_opt_specifiers()?;
        let (name, params) = self.parse_func_header()?;
        self.expect_kind(&TokenKind::Assign, "'='")?;
        let body = self.parse_block()?;
        let span = self.span_from(start, body.span());

        Ok(FuncDef {
            kind: FuncDefKind::Function {
                specifiers,
                name,
                params,
                body,
            },
            span,
        })
    }

    fn parse_opt_specifiers(&mut self) -> Result<Vec<Specifier>, ParseError> {
        if self.peek1().kind != TokenKind::LBracketBracket {
            return Ok(Vec::new());
        }
        self.advance();

        let mut specs = Vec::new();
        let (first_name, first_span) = self.expect_ident("specifier identifier")?;
        specs.push(Specifier {
            name: first_name,
            span: first_span,
        });

        while self.peek1().kind == TokenKind::Comma {
            self.advance();
            let (name, span) = self.expect_ident("specifier identifier")?;
            specs.push(Specifier { name, span });
        }

        self.expect_kind(&TokenKind::RBracketBracket, "']]'")?;
        Ok(specs)
    }

    fn parse_func_header(&mut self) -> Result<(String, Vec<String>), ParseError> {
        let (name, _) = self.expect_ident("function identifier")?;
        let params = self.parse_opt_param_list()?;
        Ok((name, params))
    }

    fn parse_opt_param_list(&mut self) -> Result<Vec<String>, ParseError> {
        if self.peek1().kind != TokenKind::LParen {
            return Ok(Vec::new());
        }
        self.advance();

        let mut params = Vec::new();
        let (first, _) = self.expect_ident("parameter identifier")?;
        params.push(first);

        while self.peek1().kind == TokenKind::Comma {
            self.advance();
            let (param, _) = self.expect_ident("parameter identifier")?;
            params.push(param);
        }

        self.expect_kind(&TokenKind::RParen, "')'")?;
        Ok(params)
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        if self.peek1().kind == TokenKind::Let {
            let start = self.advance().span;
            let bindings = self.parse_func_list()?;
            self.expect_kind(&TokenKind::In, "'in'")?;
            let body = self.parse_block()?;
            let span = self.span_from(start, body.span());
            return Ok(Block::Let {
                bindings,
                body: Box::new(body),
                span,
            });
        }

        let expr = self.parse_expr()?;
        Ok(Block::Expr(Box::new(expr)))
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        if self.peek1().kind == TokenKind::If {
            let start = self.advance().span;
            let specifiers = self.parse_opt_specifiers()?;
            let cond = self.parse_expr()?;
            self.expect_kind(&TokenKind::Then, "'then'")?;
            let then_branch = self.parse_block()?;
            self.expect_kind(&TokenKind::Else, "'else'")?;
            let else_branch = self.parse_block()?;
            let span = self.span_from(start, else_branch.span());
            return Ok(Expr::new(
                ExprKind::If {
                    specifiers,
                    cond: Box::new(cond),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                },
                span,
            ));
        }

        self.parse_logical_or()
    }

    fn parse_logical_or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_logical_and()?;
        while self.peek1().kind == TokenKind::OrOr {
            self.advance();
            let right = self.parse_logical_and()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op: BinaryOp::Or,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_logical_and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_equality()?;
        while self.peek1().kind == TokenKind::AndAnd {
            self.advance();
            let right = self.parse_equality()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op: BinaryOp::And,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_relational()?;
        loop {
            let op = match self.peek1().kind {
                TokenKind::EqEq => BinaryOp::Eq,
                TokenKind::NotEq => BinaryOp::Neq,
                _ => break,
            };
            self.advance();
            let right = self.parse_relational()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_relational(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek1().kind {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::LtEq => BinaryOp::LtEq,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::GtEq => BinaryOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_additive()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek1().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek1().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            let span = self.span_from(left.span, right.span);
            left = Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let op = match self.peek1().kind {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Plus => Some(UnaryOp::Pos),
            TokenKind::Bang => Some(UnaryOp::Not),
            _ => None,
        };

        if let Some(op) = op {
            let start = self.advance().span;
            let operand = self.parse_unary()?;
            let span = self.span_from(start, operand.span);
            return Ok(Expr::new(
                ExprKind::Unary {
                    op,
                    operand: Box::new(operand),
                },
                span,
            ));
        }

        self.parse_power()
    }

    fn parse_power(&mut self) -> Result<Expr, ParseError> {
        let base = self.parse_postfix()?;
        if self.peek1().kind == TokenKind::Caret {
            self.advance();
            let exponent = self.parse_unary()?;
            let span = self.span_from(base.span, exponent.span);
            return Ok(Expr::new(
                ExprKind::Binary {
                    op: BinaryOp::Pow,
                    left: Box::new(base),
                    right: Box::new(exponent),
                },
                span,
            ));
        }
        Ok(base)
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut callee = self.parse_primary()?;
        while self.peek1().kind == TokenKind::LParen {
            self.advance();
            let args = self.parse_arg_list()?;
            let rparen_span = self.expect_kind(&TokenKind::RParen, "')'")?.span;
            let span = self.span_from(callee.span, rparen_span);
            callee = Expr::new(
                ExprKind::Call {
                    callee: Box::new(callee),
                    args,
                },
                span,
            );
        }
        Ok(callee)
    }

    fn parse_arg_list(&mut self) -> Result<Vec<Expr>, ParseError> {
        let mut args = vec![self.parse_expr()?];
        while self.peek1().kind == TokenKind::Comma {
            self.advance();
            args.push(self.parse_expr()?);
        }
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek1();
        match &tok.kind {
            TokenKind::Df => self.parse_df_expr(),
            TokenKind::LParen => {
                let start = self.advance().span;
                let inner = self.parse_expr()?;
                let end = self.expect_kind(&TokenKind::RParen, "')'")?.span;
                Ok(Expr::new(inner.kind, self.span_from(start, end)))
            }
            TokenKind::FloatLit(val) => {
                let val = *val;
                let span = self.advance().span;
                Ok(Expr::new(ExprKind::FloatLit(val), span))
            }
            TokenKind::IntLit(val) => {
                let val = val.clone();
                let span = self.advance().span;
                Ok(Expr::new(ExprKind::IntLit(val), span))
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                let span = self.advance().span;
                Ok(Expr::new(ExprKind::Ident(name), span))
            }
            _ => Err(ParseError::unexpected(
                "expression",
                tok.kind.clone(),
                tok.lexeme.clone(),
                tok.span,
            )),
        }
    }

    fn parse_df_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect_kind(&TokenKind::Df, "'df'")?.span;
        self.expect_kind(&TokenKind::LParen, "'('")?;
        let expr = self.parse_expr()?;
        self.expect_kind(&TokenKind::Comma, "','")?;
        let (wrt, _) = self.expect_ident("differentiation variable identifier")?;
        let end = self.expect_kind(&TokenKind::RParen, "')'")?.span;
        Ok(Expr::new(
            ExprKind::Deriv {
                expr: Box::new(expr),
                wrt,
            },
            self.span_from(start, end),
        ))
    }
}

impl<'tok> Parser for Ll2Parser<'tok> {
    fn parse_program(&mut self) -> Result<Program, ParseError> {
        let start = self.peek1().span;
        let defs = self.parse_func_list()?;
        let eof_span = self.expect_kind(&TokenKind::Eof, "end of file")?.span;
        let span = self.span_from(start, eof_span);
        Ok(Program { defs, span })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer;
    use crate::parser;

    fn parse_src(src: &str) -> Result<Program, ParseError> {
        let tokens = lexer::tokenize(src).expect("lexing should succeed");
        parser::parse(&tokens)
    }

    #[test]
    fn parses_all_ten_shisui_examples() {
        let examples = [
            "output = let x = input y = input in sin(x * y)",
            "relu(x) = if x > 0.0 then x else 0.0\nrelu_d(x) = df(relu, x)(x)",
            "f3(x, y) = x*x*y + sin(x*y)\nf3xy(x, y) = df(df(f3, x), y)(x, y)",
            "f2(x, y) = x ^ y\nf2x(x, y) = df(f2, x)(x, y)\nf2y(x, y) = df(f2, y)(x, y)\noutput = f2x(2.0, 3.0)",
            "newton(f, fp, x0) = let fx = f(x0) in if abs(fx) < 0.00001 then x0 else newton(f, fp, x0 - fx / fp(x0))\noutput = newton(sin, df(sin, x), 2.0)",
            "twice(f, x) = f(f(x))\ncompose3(f, g, x) = f(g(x))\nsmooth(x) = sin(x) * x + x*x\noutput = twice(df(smooth, x), 1.0)",
            "p(x) = 2.0 * x + 1.0\nq(y) = sin(y) * y\nr(x) = let y = p(x) z = q(y) dz = df(z, x) in dz\noutput = r(0.5)",
            "h(x) = sin(x) * x\nh1(x) = df(h, x)(x)\nh2(x) = df(df(h, x), x)(x)\noutput = h2(1.0)",
            "f(x) = sin(x) * x + 2.0\noutput = f(1.0)\ng(x) = let y = 2.0 * x z = y ^ x in sin(z) + y\noutput = g(1.5)",
            "trust_me df(sin, x) = cos(x)\ntrust_me df(cos, x) = -sin(x)\ntrust_me df(exp, x) = exp(x)\ntrust_me df(ln, x) = 1.0 / x\ntrust_me df(abs, x) = if x < 0.0 then -1.0 else 1.0\ntrust_me df(sqrt, x) = 1.0 / (2.0 * sqrt(x))",
        ];

        for (idx, src) in examples.iter().enumerate() {
            let prog =
                parse_src(src).unwrap_or_else(|e| panic!("example {} failed: {}", idx + 1, e));
            assert!(!prog.defs.is_empty());
        }
    }

    #[test]
    fn parses_specifiers_and_curried_calls() {
        let src = "[[inline, pure]] f(x) = if [[smooth]] x > 0 then df(g, x)(x)(1) else 0";
        let prog = parse_src(src).unwrap();
        assert_eq!(prog.defs.len(), 1);
        match &prog.defs[0].kind {
            FuncDefKind::Function {
                specifiers,
                name,
                params,
                body,
            } => {
                assert_eq!(name, "f");
                assert_eq!(params, &vec!["x".to_string()]);
                assert_eq!(specifiers.len(), 2);
                assert_eq!(specifiers[0].name, "inline");
                assert_eq!(specifiers[1].name, "pure");
                match body {
                    Block::Expr(expr) => match &expr.kind {
                        ExprKind::If { specifiers, .. } => {
                            assert_eq!(specifiers.len(), 1);
                            assert_eq!(specifiers[0].name, "smooth");
                        }
                        other => panic!("expected If expr, got {:?}", other),
                    },
                    other => panic!("expected Expr block, got {:?}", other),
                }
            }
            other => panic!("expected Function def, got {:?}", other),
        }
    }
}
