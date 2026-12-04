use super::error::{LexError, LexErrorKind};
use super::token::{Span, Token, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Start,
    InComment,
    InIdent,
    InInt,
    SawDotAfterInt,
    InFloat,
    SawPipe,
    SawAmp,
    SawEq,
    SawBang,
    SawLt,
    SawGt,
    SawLBracket,
    SawRBracket,
}

pub struct Lexer<'src> {
    source: &'src str,
    cursor: usize,
    line: usize,
    column: usize,
    eof_emitted: bool,
}

impl<'src> Lexer<'src> {
    pub fn new(source: &'src str) -> Self {
        Self {
            source,
            cursor: 0,
            line: 1,
            column: 1,
            eof_emitted: false,
        }
    }

    pub fn tokenize_all(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();
        loop {
            let tok = self.next_token()?;
            let is_eof = tok.kind == TokenKind::Eof;
            tokens.push(tok);
            if is_eof {
                break;
            }
        }
        Ok(tokens)
    }

    fn peek_char(&self) -> Option<char> {
        self.source[self.cursor..].chars().next()
    }

    fn peek_second_char(&self) -> Option<char> {
        let mut chars = self.source[self.cursor..].chars();
        chars.next()?;
        chars.next()
    }

    fn advance_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.cursor += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(ch)
    }

    pub fn next_token(&mut self) -> Result<Token, LexError> {
        let mut state = State::Start;
        let mut start_byte = self.cursor;
        let mut start_line = self.line;
        let mut start_col = self.column;

        loop {
            let next = self.peek_char();

            match state {
                State::Start => match next {
                    None => {
                        self.eof_emitted = true;
                        let span = Span::new(self.cursor, self.cursor, self.line, self.column);
                        return Ok(Token::new(TokenKind::Eof, "", span));
                    }
                    Some(ch) if ch.is_whitespace() => {
                        self.advance_char();
                        start_byte = self.cursor;
                        start_line = self.line;
                        start_col = self.column;
                    }
                    Some('#') => {
                        self.advance_char();
                        state = State::InComment;
                    }
                    Some(ch) if ch.is_ascii_alphabetic() || ch == '_' => {
                        self.advance_char();
                        state = State::InIdent;
                    }
                    Some(ch) if ch.is_ascii_digit() => {
                        self.advance_char();
                        state = State::InInt;
                    }
                    Some('(') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::LParen,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some(')') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::RParen,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some(',') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Comma,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('+') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Plus,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('-') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Minus,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('*') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Star,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('/') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Slash,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('^') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::Caret,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    Some('|') => {
                        self.advance_char();
                        state = State::SawPipe;
                    }
                    Some('&') => {
                        self.advance_char();
                        state = State::SawAmp;
                    }
                    Some('=') => {
                        self.advance_char();
                        state = State::SawEq;
                    }
                    Some('!') => {
                        self.advance_char();
                        state = State::SawBang;
                    }
                    Some('<') => {
                        self.advance_char();
                        state = State::SawLt;
                    }
                    Some('>') => {
                        self.advance_char();
                        state = State::SawGt;
                    }
                    Some('[') => {
                        self.advance_char();
                        state = State::SawLBracket;
                    }
                    Some(']') => {
                        self.advance_char();
                        state = State::SawRBracket;
                    }
                    Some(ch) => {
                        self.advance_char();
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        return Err(LexError::new(LexErrorKind::UnexpectedChar(ch), span));
                    }
                },

                State::InComment => match next {
                    None | Some('\n') => {
                        if next == Some('\n') {
                            self.advance_char();
                        }
                        start_byte = self.cursor;
                        start_line = self.line;
                        start_col = self.column;
                        state = State::Start;
                    }
                    Some(_) => {
                        self.advance_char();
                    }
                },

                State::InIdent => match next {
                    Some(ch) if ch.is_ascii_alphanumeric() || ch == '_' => {
                        self.advance_char();
                    }
                    _ => {
                        let lexeme = &self.source[start_byte..self.cursor];
                        let kind = TokenKind::lookup_keyword(lexeme)
                            .unwrap_or_else(|| TokenKind::Ident(lexeme.to_string()));
                        return Ok(self.make_token(kind, start_byte, start_line, start_col));
                    }
                },

                State::InInt => match next {
                    Some(ch) if ch.is_ascii_digit() => {
                        self.advance_char();
                    }
                    Some('.') if self.peek_second_char().is_some_and(|c| c.is_ascii_digit()) => {
                        self.advance_char();
                        state = State::SawDotAfterInt;
                    }
                    _ => {
                        let lexeme = &self.source[start_byte..self.cursor];
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        let value = lexeme.parse::<i64>().map_err(|_| {
                            LexError::new(
                                LexErrorKind::InvalidNumberLiteral(lexeme.to_string()),
                                span,
                            )
                        })?;
                        return Ok(Token::new(TokenKind::IntLit(value), lexeme, span));
                    }
                },

                State::SawDotAfterInt => {
                    // Guaranteed at least one ASCII digit follows '.'
                    self.advance_char();
                    state = State::InFloat;
                }

                State::InFloat => match next {
                    Some(ch) if ch.is_ascii_digit() => {
                        self.advance_char();
                    }
                    _ => {
                        let lexeme = &self.source[start_byte..self.cursor];
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        let value = lexeme.parse::<f64>().map_err(|_| {
                            LexError::new(
                                LexErrorKind::InvalidNumberLiteral(lexeme.to_string()),
                                span,
                            )
                        })?;
                        return Ok(Token::new(TokenKind::FloatLit(value), lexeme, span));
                    }
                },

                State::SawPipe => match next {
                    Some('|') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::OrOr,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        return Err(LexError::new(LexErrorKind::UnexpectedSinglePipe, span));
                    }
                },

                State::SawAmp => match next {
                    Some('&') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::AndAnd,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        return Err(LexError::new(LexErrorKind::UnexpectedSingleAmpersand, span));
                    }
                },

                State::SawEq => match next {
                    Some('=') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::EqEq,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        return Ok(self.make_token(
                            TokenKind::Assign,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                },

                State::SawBang => match next {
                    Some('=') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::NotEq,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        return Ok(self.make_token(
                            TokenKind::Bang,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                },

                State::SawLt => match next {
                    Some('=') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::LtEq,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        return Ok(self.make_token(
                            TokenKind::Lt,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                },

                State::SawGt => match next {
                    Some('=') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::GtEq,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        return Ok(self.make_token(
                            TokenKind::Gt,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                },

                State::SawLBracket => match next {
                    Some('[') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::LBracketBracket,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        return Err(LexError::new(
                            LexErrorKind::UnexpectedSingleBracket('['),
                            span,
                        ));
                    }
                },

                State::SawRBracket => match next {
                    Some(']') => {
                        self.advance_char();
                        return Ok(self.make_token(
                            TokenKind::RBracketBracket,
                            start_byte,
                            start_line,
                            start_col,
                        ));
                    }
                    _ => {
                        let span = Span::new(start_byte, self.cursor, start_line, start_col);
                        return Err(LexError::new(
                            LexErrorKind::UnexpectedSingleBracket(']'),
                            span,
                        ));
                    }
                },
            }
        }
    }

    fn make_token(
        &self,
        kind: TokenKind,
        start_byte: usize,
        start_line: usize,
        start_col: usize,
    ) -> Token {
        let lexeme = &self.source[start_byte..self.cursor];
        let span = Span::new(start_byte, self.cursor, start_line, start_col);
        Token::new(kind, lexeme, span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_specifiers_and_function_def() {
        let src = "[[inline, pure]] f3(x, y) = x*x*y + sin(x*y) # comment\n";
        let tokens = Lexer::new(src).tokenize_all().unwrap();
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();

        assert_eq!(
            kinds,
            vec![
                TokenKind::LBracketBracket,
                TokenKind::Ident("inline".into()),
                TokenKind::Comma,
                TokenKind::Ident("pure".into()),
                TokenKind::RBracketBracket,
                TokenKind::Ident("f3".into()),
                TokenKind::LParen,
                TokenKind::Ident("x".into()),
                TokenKind::Comma,
                TokenKind::Ident("y".into()),
                TokenKind::RParen,
                TokenKind::Assign,
                TokenKind::Ident("x".into()),
                TokenKind::Star,
                TokenKind::Ident("x".into()),
                TokenKind::Star,
                TokenKind::Ident("y".into()),
                TokenKind::Plus,
                TokenKind::Ident("sin".into()),
                TokenKind::LParen,
                TokenKind::Ident("x".into()),
                TokenKind::Star,
                TokenKind::Ident("y".into()),
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn lexes_trust_me_and_if_specifiers() {
        let src = "trust_me df(abs, x) = if [[smooth]] x < 0.0 then -1.0 else 1.0";
        let tokens = Lexer::new(src).tokenize_all().unwrap();
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();

        assert_eq!(
            kinds,
            vec![
                TokenKind::TrustMe,
                TokenKind::Df,
                TokenKind::LParen,
                TokenKind::Ident("abs".into()),
                TokenKind::Comma,
                TokenKind::Ident("x".into()),
                TokenKind::RParen,
                TokenKind::Assign,
                TokenKind::If,
                TokenKind::LBracketBracket,
                TokenKind::Ident("smooth".into()),
                TokenKind::RBracketBracket,
                TokenKind::Ident("x".into()),
                TokenKind::Lt,
                TokenKind::FloatLit(0.0),
                TokenKind::Then,
                TokenKind::Minus,
                TokenKind::FloatLit(1.0),
                TokenKind::Else,
                TokenKind::FloatLit(1.0),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn rejects_single_bracket() {
        let err = Lexer::new("[inline] f(x) = x").tokenize_all().unwrap_err();
        assert_eq!(err.kind, LexErrorKind::UnexpectedSingleBracket('['));
        assert_eq!(err.span.line, 1);
        assert_eq!(err.span.column, 1);
    }
}
