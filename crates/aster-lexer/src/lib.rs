use aster_diag::Diagnostic;
use aster_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Let,
    Fn,
    Return,
    If,
    Else,
    While,
    True,
    False,
    Ident(String),
    Integer(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Colon,
    Semicolon,
    Comma,
    Arrow,
    Equal,
    EqualEqual,
    BangEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    AndAnd,
    OrOr,
    Plus,
    Minus,
    Star,
    Slash,
    Eof,
}

#[derive(Debug, Default)]
pub struct LexResult {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(source: &str) -> LexResult {
    let mut lexer = Lexer::new(source);
    lexer.lex_all();
    lexer.finish()
}

struct Lexer<'src> {
    source: &'src str,
    chars: Vec<char>,
    current: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl<'src> Lexer<'src> {
    fn new(source: &'src str) -> Self {
        Self {
            source,
            chars: source.chars().collect(),
            current: 0,
            tokens: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn finish(mut self) -> LexResult {
        let eof = Span::new(self.source.len(), self.source.len());
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            span: eof,
        });
        LexResult {
            tokens: self.tokens,
            diagnostics: self.diagnostics,
        }
    }

    fn lex_all(&mut self) {
        while !self.is_at_end() {
            let start = self.current;
            let ch = self.advance();
            match ch {
                ' ' | '\t' | '\r' | '\n' => {}
                '(' => self.push(TokenKind::LParen, start),
                ')' => self.push(TokenKind::RParen, start),
                '{' => self.push(TokenKind::LBrace, start),
                '}' => self.push(TokenKind::RBrace, start),
                ':' => self.push(TokenKind::Colon, start),
                ';' => self.push(TokenKind::Semicolon, start),
                ',' => self.push(TokenKind::Comma, start),
                '=' => {
                    if self.match_char('=') {
                        self.tokens.push(Token {
                            kind: TokenKind::EqualEqual,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.push(TokenKind::Equal, start);
                    }
                }
                '!' => {
                    if self.match_char('=') {
                        self.tokens.push(Token {
                            kind: TokenKind::BangEqual,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.diagnostics.push(
                            Diagnostic::error("unexpected character `!`")
                                .with_label(Span::new(start, self.current), "did you mean `!=`?"),
                        );
                    }
                }
                '<' => {
                    if self.match_char('=') {
                        self.tokens.push(Token {
                            kind: TokenKind::LessEqual,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.push(TokenKind::Less, start);
                    }
                }
                '>' => {
                    if self.match_char('=') {
                        self.tokens.push(Token {
                            kind: TokenKind::GreaterEqual,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.push(TokenKind::Greater, start);
                    }
                }
                '&' => {
                    if self.match_char('&') {
                        self.tokens.push(Token {
                            kind: TokenKind::AndAnd,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.diagnostics.push(
                            Diagnostic::error("unexpected character `&`")
                                .with_label(Span::new(start, self.current), "did you mean `&&`?"),
                        );
                    }
                }
                '|' => {
                    if self.match_char('|') {
                        self.tokens.push(Token {
                            kind: TokenKind::OrOr,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.diagnostics.push(
                            Diagnostic::error("unexpected character `|`")
                                .with_label(Span::new(start, self.current), "did you mean `||`?"),
                        );
                    }
                }
                '+' => self.push(TokenKind::Plus, start),
                '*' => self.push(TokenKind::Star, start),
                '/' => self.push(TokenKind::Slash, start),
                '-' => {
                    if self.match_char('>') {
                        self.tokens.push(Token {
                            kind: TokenKind::Arrow,
                            span: Span::new(start, self.current),
                        });
                    } else {
                        self.push(TokenKind::Minus, start);
                    }
                }
                '0'..='9' => self.lex_number(start),
                'a'..='z' | 'A'..='Z' | '_' => self.lex_ident(start),
                _ => {
                    self.diagnostics.push(
                        Diagnostic::error(format!("unexpected character `{ch}`"))
                            .with_label(Span::new(start, self.current), "invalid token"),
                    );
                }
            }
        }
    }

    fn lex_number(&mut self, start: usize) {
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.advance();
        }
        let text = self.slice(start, self.current);
        self.tokens.push(Token {
            kind: TokenKind::Integer(text.to_owned()),
            span: Span::new(start, self.current),
        });
    }

    fn lex_ident(&mut self, start: usize) {
        while self
            .peek()
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            self.advance();
        }

        let text = self.slice(start, self.current);
        let kind = match text {
            "let" => TokenKind::Let,
            "fn" => TokenKind::Fn,
            "return" => TokenKind::Return,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            _ => TokenKind::Ident(text.to_owned()),
        };

        self.tokens.push(Token {
            kind,
            span: Span::new(start, self.current),
        });
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(start, start + 1),
        });
    }

    fn is_at_end(&self) -> bool {
        self.current >= self.chars.len()
    }

    fn advance(&mut self) -> char {
        let ch = self.chars[self.current];
        self.current += 1;
        ch
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.current).copied()
    }

    fn match_char(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.current += 1;
            true
        } else {
            false
        }
    }

    fn slice(&self, start: usize, end: usize) -> &str {
        &self.source[start..end]
    }
}

#[cfg(test)]
mod tests {
    use super::{TokenKind, lex};

    #[test]
    fn lexes_keywords_identifiers_and_comparison_ops() {
        let result = lex("if a <= 3 && b != 4 { return true; } else { false }");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

        let kinds: Vec<TokenKind> = result.tokens.into_iter().map(|token| token.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TokenKind::If,
                TokenKind::Ident("a".into()),
                TokenKind::LessEqual,
                TokenKind::Integer("3".into()),
                TokenKind::AndAnd,
                TokenKind::Ident("b".into()),
                TokenKind::BangEqual,
                TokenKind::Integer("4".into()),
                TokenKind::LBrace,
                TokenKind::Return,
                TokenKind::True,
                TokenKind::Semicolon,
                TokenKind::RBrace,
                TokenKind::Else,
                TokenKind::LBrace,
                TokenKind::False,
                TokenKind::RBrace,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn reports_unexpected_characters() {
        let result = lex("@");
        assert_eq!(result.diagnostics.len(), 1);
    }
}
