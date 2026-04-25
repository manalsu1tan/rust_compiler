use aster_ast::{
    BinaryOp, Block, Expr, FunctionDecl, Item, LetDecl, Param, Program, ReturnStmt, Stmt,
    TypeRef,
};
use aster_diag::Diagnostic;
use aster_lexer::{LexResult, Token, TokenKind, lex};
use aster_span::Span;

#[derive(Debug)]
pub struct ParseResult {
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str) -> ParseResult {
    let lexed = lex(source);
    let mut parser = Parser::new(lexed);
    let program = parser.parse_program();
    ParseResult {
        program,
        diagnostics: parser.diagnostics,
    }
}

struct Parser {
    tokens: Vec<Token>,
    current: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    fn new(lexed: LexResult) -> Self {
        Self {
            tokens: lexed.tokens,
            current: 0,
            diagnostics: lexed.diagnostics,
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut items = Vec::new();
        while !self.is_at_end() {
            if self.matches(|kind| matches!(kind, TokenKind::Eof)) {
                break;
            }
            items.push(self.parse_item());
        }
        Program { items }
    }

    fn parse_item(&mut self) -> Item {
        if self.matches(|kind| matches!(kind, TokenKind::Fn)) {
            return self.parse_function();
        }
        if self.matches(|kind| matches!(kind, TokenKind::Let)) {
            return self.parse_let();
        }

        let expr = self.parse_expression();
        self.expect_semicolon("expected `;` after expression");
        Item::Expr(expr)
    }

    fn parse_function(&mut self) -> Item {
        let fn_span = self.previous().span;
        let name = self.expect_ident("expected function name after `fn`");
        self.expect(
            |kind| matches!(kind, TokenKind::LParen),
            "expected `(` after function name",
        );
        let params = self.parse_params();
        self.expect(
            |kind| matches!(kind, TokenKind::Arrow),
            "expected `->` after parameter list",
        );
        let return_type = self.parse_type_ref("expected return type after `->`");
        let body = self.parse_block();
        Item::Function(FunctionDecl {
            name,
            params,
            return_type,
            span: fn_span.merge(body.span),
            body,
        })
    }

    fn parse_params(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        if self.check(|kind| matches!(kind, TokenKind::RParen)) {
            self.advance();
            return params;
        }

        loop {
            let start = self.peek().span;
            let name = self.expect_ident("expected parameter name");
            self.expect(
                |kind| matches!(kind, TokenKind::Colon),
                "expected `:` after parameter name",
            );
            let ty = self.parse_type_ref("expected parameter type");
            params.push(Param {
                name,
                span: start.merge(ty.span),
                ty,
            });

            if self.matches(|kind| matches!(kind, TokenKind::Comma)) {
                continue;
            }

            self.expect(
                |kind| matches!(kind, TokenKind::RParen),
                "expected `)` after parameter list",
            );
            break;
        }

        params
    }

    fn parse_type_ref(&mut self, message: &str) -> TypeRef {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Ident(name) => TypeRef {
                name,
                span: token.span,
            },
            other => {
                self.diagnostics.push(
                    Diagnostic::error(message)
                        .with_label(token.span, format!("found {:?}", other)),
                );
                TypeRef {
                    name: "_error".into(),
                    span: token.span,
                }
            }
        }
    }

    fn parse_let(&mut self) -> Item {
        let let_span = self.previous().span;
        let name = self.expect_ident("expected identifier after `let`");
        self.expect(
            |kind| matches!(kind, TokenKind::Equal),
            "expected `=` in let declaration",
        );
        let value = self.parse_expression();
        self.expect_semicolon("expected `;` after let declaration");
        Item::Let(LetDecl {
            name,
            span: let_span.merge(value.span()),
            value,
        })
    }

    fn parse_block(&mut self) -> Block {
        let lbrace = self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "expected `{` to start block",
        );
        let mut statements = Vec::new();
        let mut tail = None;

        while !self.check(|kind| matches!(kind, TokenKind::RBrace | TokenKind::Eof)) {
            if self.matches(|kind| matches!(kind, TokenKind::Let)) {
                if let Item::Let(decl) = self.parse_let() {
                    statements.push(Stmt::Let(decl));
                }
                continue;
            }
            if self.matches(|kind| matches!(kind, TokenKind::Return)) {
                statements.push(Stmt::Return(self.parse_return_stmt()));
                continue;
            }

            let expr = self.parse_expression();
            if self.matches(|kind| matches!(kind, TokenKind::Semicolon)) {
                statements.push(Stmt::Expr(expr));
            } else {
                tail = Some(Box::new(expr));
                break;
            }
        }

        let rbrace = self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "expected `}` to close block",
        );
        Block {
            statements,
            tail,
            span: lbrace.merge(rbrace),
        }
    }

    fn parse_return_stmt(&mut self) -> ReturnStmt {
        let return_span = self.previous().span;
        if self.check(|kind| matches!(kind, TokenKind::Semicolon)) {
            let semi = self.expect(
                |kind| matches!(kind, TokenKind::Semicolon),
                "expected `;` after return statement",
            );
            return ReturnStmt {
                value: None,
                span: return_span.merge(semi),
            };
        }

        let value = self.parse_expression();
        let semi = self.expect(
            |kind| matches!(kind, TokenKind::Semicolon),
            "expected `;` after return statement",
        );
        ReturnStmt {
            value: Some(value),
            span: return_span.merge(semi),
        }
    }

    fn parse_expression(&mut self) -> Expr {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Expr {
        let mut expr = self.parse_and();
        while self.matches(|kind| matches!(kind, TokenKind::OrOr)) {
            let right = self.parse_and();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op: BinaryOp::OrOr,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_and(&mut self) -> Expr {
        let mut expr = self.parse_equality();
        while self.matches(|kind| matches!(kind, TokenKind::AndAnd)) {
            let right = self.parse_equality();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op: BinaryOp::AndAnd,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_equality(&mut self) -> Expr {
        let mut expr = self.parse_comparison();
        loop {
            let op = if self.matches(|kind| matches!(kind, TokenKind::EqualEqual)) {
                Some(BinaryOp::EqualEqual)
            } else if self.matches(|kind| matches!(kind, TokenKind::BangEqual)) {
                Some(BinaryOp::BangEqual)
            } else {
                None
            };

            let Some(op) = op else { break };
            let right = self.parse_comparison();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_comparison(&mut self) -> Expr {
        let mut expr = self.parse_addition();
        loop {
            let op = if self.matches(|kind| matches!(kind, TokenKind::Less)) {
                Some(BinaryOp::Less)
            } else if self.matches(|kind| matches!(kind, TokenKind::LessEqual)) {
                Some(BinaryOp::LessEqual)
            } else if self.matches(|kind| matches!(kind, TokenKind::Greater)) {
                Some(BinaryOp::Greater)
            } else if self.matches(|kind| matches!(kind, TokenKind::GreaterEqual)) {
                Some(BinaryOp::GreaterEqual)
            } else {
                None
            };

            let Some(op) = op else { break };
            let right = self.parse_addition();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_addition(&mut self) -> Expr {
        let mut expr = self.parse_multiplication();
        loop {
            let op = if self.matches(|kind| matches!(kind, TokenKind::Plus)) {
                Some(BinaryOp::Add)
            } else if self.matches(|kind| matches!(kind, TokenKind::Minus)) {
                Some(BinaryOp::Sub)
            } else {
                None
            };

            let Some(op) = op else { break };
            let right = self.parse_multiplication();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_multiplication(&mut self) -> Expr {
        let mut expr = self.parse_call();
        loop {
            let op = if self.matches(|kind| matches!(kind, TokenKind::Star)) {
                Some(BinaryOp::Mul)
            } else if self.matches(|kind| matches!(kind, TokenKind::Slash)) {
                Some(BinaryOp::Div)
            } else {
                None
            };

            let Some(op) = op else { break };
            let right = self.parse_call();
            let span = expr.span().merge(right.span());
            expr = Expr::Binary {
                left: Box::new(expr),
                op,
                right: Box::new(right),
                span,
            };
        }
        expr
    }

    fn parse_call(&mut self) -> Expr {
        let mut expr = self.parse_primary();
        loop {
            if !self.matches(|kind| matches!(kind, TokenKind::LParen)) {
                break;
            }
            let mut args = Vec::new();
            if !self.check(|kind| matches!(kind, TokenKind::RParen)) {
                loop {
                    args.push(self.parse_expression());
                    if !self.matches(|kind| matches!(kind, TokenKind::Comma)) {
                        break;
                    }
                }
            }
            let r_paren = self.expect(
                |kind| matches!(kind, TokenKind::RParen),
                "expected `)` after call arguments",
            );
            let span = expr.span().merge(r_paren);
            expr = Expr::Call {
                callee: Box::new(expr),
                args,
                span,
            };
        }
        expr
    }

    fn parse_primary(&mut self) -> Expr {
        if self.matches(|kind| matches!(kind, TokenKind::If)) {
            return self.parse_if_expr();
        }

        let token = self.advance().clone();
        match token.kind {
            TokenKind::Integer(value) => Expr::Integer {
                value,
                span: token.span,
            },
            TokenKind::True => Expr::Bool {
                value: true,
                span: token.span,
            },
            TokenKind::False => Expr::Bool {
                value: false,
                span: token.span,
            },
            TokenKind::Ident(name) => Expr::Ident {
                name,
                span: token.span,
            },
            TokenKind::LParen => {
                let expr = self.parse_expression();
                self.expect(
                    |kind| matches!(kind, TokenKind::RParen),
                    "expected `)` after expression",
                );
                expr
            }
            _ => {
                self.diagnostics.push(
                    Diagnostic::error("expected expression")
                        .with_label(token.span, "parser expected an expression here"),
                );
                Expr::Ident {
                    name: "_error".into(),
                    span: token.span,
                }
            }
        }
    }

    fn parse_if_expr(&mut self) -> Expr {
        let if_span = self.previous().span;
        let condition = self.parse_expression();
        let then_branch = self.parse_block();
        self.expect(
            |kind| matches!(kind, TokenKind::Else),
            "expected `else` after `if` branch",
        );
        let else_branch = self.parse_block();
        let span = if_span.merge(else_branch.span);
        Expr::If {
            condition: Box::new(condition),
            then_branch,
            else_branch,
            span,
        }
    }

    fn expect_ident(&mut self, message: &str) -> String {
        match self.advance().kind.clone() {
            TokenKind::Ident(name) => name,
            other => {
                self.diagnostics.push(
                    Diagnostic::error(message)
                        .with_label(self.previous().span, format!("found {:?}", other)),
                );
                "_error".into()
            }
        }
    }

    fn expect_semicolon(&mut self, message: &str) {
        self.expect(|kind| matches!(kind, TokenKind::Semicolon), message);
    }

    fn expect(&mut self, predicate: impl Fn(&TokenKind) -> bool, message: &str) -> Span {
        if self.check(&predicate) {
            let span = self.peek().span;
            self.advance();
            span
        } else {
            let span = self.peek().span;
            self.diagnostics
                .push(Diagnostic::error(message).with_label(span, "unexpected token"));
            span
        }
    }

    fn matches(&mut self, predicate: impl Fn(&TokenKind) -> bool) -> bool {
        if self.check(&predicate) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn check(&self, predicate: impl Fn(&TokenKind) -> bool) -> bool {
        predicate(&self.peek().kind)
    }

    fn advance(&mut self) -> &Token {
        if !self.is_at_end() {
            self.current += 1;
        }
        self.previous()
    }

    fn is_at_end(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.current]
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.current.saturating_sub(1)]
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use aster_ast::{BinaryOp, Expr, Item, Stmt};

    #[test]
    fn respects_operator_precedence() {
        let result = parse("1 + 2 * 3 < 9 && true;");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);

        let Item::Expr(Expr::Binary { op, right, .. }) = &result.program.items[0] else {
            panic!("expected binary expression");
        };
        assert_eq!(*op, BinaryOp::AndAnd);

        let Expr::Bool { value, .. } = &**right else {
            panic!("expected bool rhs");
        };
        assert!(*value);
    }

    #[test]
    fn parses_let_declarations() {
        let result = parse("let answer = add(40, 2);");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert!(matches!(result.program.items[0], Item::Let(_)));
    }

    #[test]
    fn reports_missing_semicolon() {
        let result = parse("let x = 1");
        assert_eq!(result.diagnostics.len(), 1);
    }

    #[test]
    fn parses_function_declarations_with_typed_params() {
        let result = parse("fn add(a: i32, b: i32) -> i32 { a + b }");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let Item::Function(function) = &result.program.items[0] else {
            panic!("expected function");
        };
        assert_eq!(function.name, "add");
        assert_eq!(function.params.len(), 2);
        assert_eq!(function.return_type.name, "i32");
        assert!(function.body.tail.is_some());
    }

    #[test]
    fn parses_if_expression_with_blocks() {
        let result = parse("if 1 < 2 { 3 } else { 4 };");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let Item::Expr(Expr::If { .. }) = &result.program.items[0] else {
            panic!("expected if expression");
        };
    }

    #[test]
    fn parses_explicit_return_statements() {
        let result = parse("fn add(a: i32, b: i32) -> i32 { return a + b; }");
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let Item::Function(function) = &result.program.items[0] else {
            panic!("expected function");
        };
        assert!(matches!(function.body.statements[0], Stmt::Return(_)));
        assert!(function.body.tail.is_none());
    }
}
