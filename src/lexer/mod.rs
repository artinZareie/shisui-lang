pub mod dfa;
pub mod error;
pub mod token;

pub use dfa::Lexer;
pub use error::LexError;
pub use token::{Span, Token, TokenKind};

pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    Lexer::new(source).tokenize_all()
}
