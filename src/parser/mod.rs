pub mod ast;
pub mod error;
pub mod ll2;

pub use ast::{BinaryOp, Block, Expr, ExprKind, FuncDef, FuncDefKind, Program, Specifier, UnaryOp};
pub use error::{ParseError, ParseErrorKind};
pub use ll2::Ll2Parser;

use crate::lexer::Token;

pub trait Parser {
    fn parse_program(&mut self) -> Result<Program, ParseError>;
}

pub fn parse(tokens: &[Token]) -> Result<Program, ParseError> {
    Ll2Parser::new(tokens).parse_program()
}
