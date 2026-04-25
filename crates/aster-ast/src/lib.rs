use aster_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Function(FunctionDecl),
    Let(LetDecl),
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: TypeRef,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: TypeRef,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetDecl {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    Let(LetDecl),
    Expr(Expr),
    Return(ReturnStmt),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReturnStmt {
    pub value: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRef {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Integer { value: String, span: Span },
    Bool { value: bool, span: Span },
    Ident { name: String, span: Span },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
        span: Span,
    },
    If {
        condition: Box<Expr>,
        then_branch: Block,
        else_branch: Block,
        span: Span,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        span: Span,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    EqualEqual,
    BangEqual,
    AndAnd,
    OrOr,
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Integer { span, .. }
            | Expr::Bool { span, .. }
            | Expr::Ident { span, .. }
            | Expr::Binary { span, .. }
            | Expr::If { span, .. }
            | Expr::Call { span, .. } => *span,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BinaryOp, Expr, ReturnStmt, TypeRef};
    use aster_span::Span;

    #[test]
    fn expr_span_returns_attached_span() {
        let expr = Expr::Binary {
            left: Box::new(Expr::Integer {
                value: "1".into(),
                span: Span::new(0, 1),
            }),
            op: BinaryOp::Add,
            right: Box::new(Expr::Integer {
                value: "2".into(),
                span: Span::new(4, 5),
            }),
            span: Span::new(0, 5),
        };

        assert_eq!(expr.span(), Span::new(0, 5));
    }

    #[test]
    fn type_ref_keeps_name() {
        let ty = TypeRef {
            name: "i32".into(),
            span: Span::new(0, 3),
        };

        assert_eq!(ty.name, "i32");
    }

    #[test]
    fn return_stmt_can_omit_value() {
        let ret = ReturnStmt {
            value: None,
            span: Span::new(0, 7),
        };

        assert!(ret.value.is_none());
    }
}
