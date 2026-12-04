use std::fmt;

use num_bigint::BigInt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
}

impl Span {
    pub fn new(start: usize, end: usize, line: usize, column: usize) -> Self {
        Self {
            start,
            end,
            line,
            column,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    TrustMe,
    Df,
    Let,
    In,
    If,
    Then,
    Else,

    Ident(String),
    IntLit(BigInt),
    FloatLit(f64),

    LBracketBracket,
    RBracketBracket,

    LParen,
    RParen,
    Comma,
    Assign,

    OrOr,
    AndAnd,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Bang,

    Plus,
    Minus,
    Star,
    Slash,
    Caret,

    Eof,
}

impl TokenKind {
    pub fn lookup_keyword(lexeme: &str) -> Option<Self> {
        match lexeme {
            "trust_me" => Some(Self::TrustMe),
            "df" => Some(Self::Df),
            "let" => Some(Self::Let),
            "in" => Some(Self::In),
            "if" => Some(Self::If),
            "then" => Some(Self::Then),
            "else" => Some(Self::Else),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub lexeme: String,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, lexeme: impl Into<String>, span: Span) -> Self {
        Self {
            kind,
            lexeme: lexeme.into(),
            span,
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?}({:?}) at {}:{}",
            self.kind, self.lexeme, self.span.line, self.span.column
        )
    }
}
