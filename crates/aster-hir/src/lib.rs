use aster_ast::{BinaryOp, Block, Expr, FunctionDecl, Item, Program, Stmt};
use aster_sema::{Analysis, SymbolId, TypeId, TypeInfo, TYPE_BOOL, TYPE_NEVER, TYPE_UNIT};
use aster_span::Span;
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirProgram {
    pub functions: Vec<HirFunction>,
    pub top_level: HirBlock,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirFunction {
    pub symbol: SymbolId,
    pub function_type: TypeId,
    pub params: Vec<HirParam>,
    pub return_type: TypeId,
    pub body: HirBlock,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirParam {
    pub symbol: SymbolId,
    pub ty: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirBlock {
    pub statements: Vec<HirStmt>,
    pub tail: Option<Box<HirExpr>>,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HirStmt {
    Let(HirLet),
    Discard(HirExpr),
    Call(HirCall),
    If(HirIf),
    Return(HirReturn),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirLet {
    pub symbol: SymbolId,
    pub value: HirExpr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirReturn {
    pub value: Option<HirExpr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirIf {
    pub condition: HirExpr,
    pub then_branch: HirBlock,
    pub else_branch: HirBlock,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirCall {
    pub callee: SymbolId,
    pub args: Vec<HirExpr>,
    pub result_type: TypeId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HirExprKind {
    Integer(String),
    Bool(bool),
    Symbol(SymbolId),
    Block(HirBlock),
    Binary {
        op: BinaryOp,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
    },
    Call {
        callee: SymbolId,
        args: Vec<HirExpr>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    pub message: String,
}

impl VerifyError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

pub fn lower(program: &Program, analysis: &Analysis) -> HirProgram {
    let mut functions = Vec::new();
    let mut top_level_statements = Vec::new();
    let mut top_level_tail = None;
    let mut last_span = Span::default();

    for item in &program.items {
        match item {
            Item::Function(function) => functions.push(lower_function(function, analysis)),
            Item::Let(decl) => {
                last_span = decl.span;
                top_level_statements.push(HirStmt::Let(HirLet {
                    symbol: analysis.let_symbol_at(decl.span).expect("resolved let symbol"),
                    value: lower_expr(&decl.value, analysis),
                    span: decl.span,
                }));
            }
            Item::Expr(expr) => {
                last_span = expr.span();
                let lowered = lower_expr(expr, analysis);
                top_level_tail = Some(Box::new(lowered));
            }
        }
    }

    let top_level_ty = top_level_tail
        .as_ref()
        .map(|expr| expr.ty)
        .unwrap_or(TYPE_UNIT);

    HirProgram {
        functions,
        top_level: HirBlock {
            statements: top_level_statements,
            tail: top_level_tail,
            ty: top_level_ty,
            span: last_span,
        },
    }
}

pub fn verify_program(program: &HirProgram, analysis: &Analysis) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();

    for function in &program.functions {
        verify_function(function, analysis, &mut errors);
    }
    verify_top_level(&program.top_level, analysis, &mut errors);

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub fn pretty_print_program(program: &HirProgram) -> String {
    let mut out = String::new();

    for (index, function) in program.functions.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        pretty_print_function(&mut out, function, None);
    }

    if !program.functions.is_empty() {
        out.push('\n');
    }
    pretty_print_top_level(&mut out, &program.top_level, None);
    out
}

pub fn pretty_print_program_with_analysis(program: &HirProgram, analysis: &Analysis) -> String {
    let mut out = String::new();

    for (index, function) in program.functions.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        pretty_print_function(&mut out, function, Some(analysis));
    }

    if !program.functions.is_empty() {
        out.push('\n');
    }
    pretty_print_top_level(&mut out, &program.top_level, Some(analysis));
    out
}

fn lower_function(function: &FunctionDecl, analysis: &Analysis) -> HirFunction {
    let resolved = analysis
        .function_at(function.span)
        .expect("resolved function metadata");
    let body = lower_block(&function.body, analysis);
    HirFunction {
        symbol: resolved.symbol,
        function_type: resolved.function_type,
        params: resolved
            .param_symbols
            .iter()
            .map(|symbol| HirParam {
                symbol: *symbol,
                ty: analysis.symbol(*symbol).ty,
            })
            .collect(),
        return_type: resolved.return_type,
        body,
        span: function.span,
    }
}

fn lower_block(block: &Block, analysis: &Analysis) -> HirBlock {
    let statements = block
        .statements
        .iter()
        .map(|stmt| lower_stmt(stmt, analysis))
        .collect::<Vec<_>>();
    let tail = match block.tail.as_deref() {
        Some(Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        }) => {
            let mut statements = statements;
            statements.push(HirStmt::If(HirIf {
                condition: lower_expr(condition, analysis),
                then_branch: lower_block(then_branch, analysis),
                else_branch: lower_block(else_branch, analysis),
                ty: analysis
                    .expr_type_at(block.tail.as_deref().expect("tail expr").span())
                    .expect("resolved if type"),
                span: block.tail.as_deref().expect("tail expr").span(),
            }));
            let ty = analysis.block_type_at(block.span).unwrap_or(TYPE_UNIT);
            return HirBlock {
                statements,
                tail: None,
                ty,
                span: block.span,
            };
        }
        Some(expr) => Some(Box::new(lower_expr(expr, analysis))),
        None => None,
    };
    let ty = analysis.block_type_at(block.span).unwrap_or_else(|| {
        tail.as_ref().map(|expr| expr.ty).unwrap_or(TYPE_UNIT)
    });
    HirBlock {
        statements,
        tail,
        ty,
        span: block.span,
    }
}

fn lower_stmt(stmt: &Stmt, analysis: &Analysis) -> HirStmt {
    match stmt {
        Stmt::Let(decl) => HirStmt::Let(HirLet {
            symbol: analysis.let_symbol_at(decl.span).expect("resolved let symbol"),
            value: lower_expr(&decl.value, analysis),
            span: decl.span,
        }),
        Stmt::Expr(Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        }) => HirStmt::If(HirIf {
            condition: lower_expr(condition, analysis),
            then_branch: lower_block(then_branch, analysis),
            else_branch: lower_block(else_branch, analysis),
            ty: analysis
                .expr_type_at(stmt_span(stmt))
                .expect("resolved if statement type"),
            span: stmt_span(stmt),
        }),
        Stmt::Expr(Expr::Call { callee, args, .. }) => HirStmt::Call(HirCall {
            callee: analysis.expr_symbol_at(callee.span()).expect("resolved callee symbol"),
            args: args.iter().map(|arg| lower_expr(arg, analysis)).collect(),
            result_type: analysis
                .expr_type_at(stmt_span(stmt))
                .expect("resolved call statement type"),
            span: stmt_span(stmt),
        }),
        Stmt::Expr(expr) => HirStmt::Discard(lower_expr(expr, analysis)),
        Stmt::Return(ret) => HirStmt::Return(HirReturn {
            value: ret.value.as_ref().map(|expr| lower_expr(expr, analysis)),
            span: ret.span,
        }),
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let(decl) => decl.span,
        Stmt::Expr(expr) => expr.span(),
        Stmt::Return(ret) => ret.span,
    }
}

fn lower_expr(expr: &Expr, analysis: &Analysis) -> HirExpr {
    let ty = analysis.expr_type_at(expr.span()).expect("resolved expression type");
    let kind = match expr {
        Expr::Integer { value, .. } => HirExprKind::Integer(value.clone()),
        Expr::Bool { value, .. } => HirExprKind::Bool(*value),
        Expr::Ident { .. } => {
            HirExprKind::Symbol(analysis.expr_symbol_at(expr.span()).expect("resolved symbol"))
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => HirExprKind::Block(HirBlock {
            statements: vec![HirStmt::If(HirIf {
                condition: lower_expr(condition, analysis),
                then_branch: lower_block(then_branch, analysis),
                else_branch: lower_block(else_branch, analysis),
                ty,
                span: expr.span(),
            })],
            tail: None,
            ty,
            span: expr.span(),
        }),
        Expr::Binary {
            left, op, right, ..
        } => HirExprKind::Binary {
            op: *op,
            left: Box::new(lower_expr(left, analysis)),
            right: Box::new(lower_expr(right, analysis)),
        },
        Expr::Call { callee, args, .. } => HirExprKind::Call {
            callee: analysis.expr_symbol_at(callee.span()).expect("resolved callee symbol"),
            args: args.iter().map(|arg| lower_expr(arg, analysis)).collect(),
        },
    };

    HirExpr {
        kind,
        ty,
        span: expr.span(),
    }
}

fn verify_top_level(block: &HirBlock, analysis: &Analysis, errors: &mut Vec<VerifyError>) {
    verify_block(block, analysis, errors, None);
}

fn verify_function(function: &HirFunction, analysis: &Analysis, errors: &mut Vec<VerifyError>) {
    let function_symbol = expect_symbol(function.symbol, analysis, errors, "function");
    expect_type(function.function_type, analysis, errors, "function type");
    expect_type(function.return_type, analysis, errors, "function return type");

    if let Some(symbol) = function_symbol {
        if symbol.ty != function.function_type {
            errors.push(VerifyError::new(format!(
                "function `{}` type id {} does not match symbol type id {}",
                symbol.name,
                function.function_type.index(),
                symbol.ty.index()
            )));
        }
    }

    match analysis.types.get(function.function_type.index()) {
        Some(TypeInfo::Function(signature)) => {
            if signature.params.len() != function.params.len() {
                let name = function_symbol
                    .map(|symbol| symbol.name.clone())
                    .unwrap_or_else(|| format!("fn#{}", function.symbol.index()));
                errors.push(VerifyError::new(format!(
                    "function `{name}` has {} params but function type expects {}",
                    function.params.len(),
                    signature.params.len()
                )));
            }

            for (index, param) in function.params.iter().enumerate() {
                let symbol = expect_symbol(param.symbol, analysis, errors, "parameter");
                expect_type(param.ty, analysis, errors, "parameter type");

                if let Some(expected_ty) = signature.params.get(index) {
                    if *expected_ty != param.ty {
                        let name = symbol
                            .map(|symbol| symbol.name.clone())
                            .unwrap_or_else(|| format!("param#{}", param.symbol.index()));
                        errors.push(VerifyError::new(format!(
                            "parameter `{name}` type {} does not match function signature type {}",
                            type_name(param.ty, Some(analysis)),
                            type_name(*expected_ty, Some(analysis))
                        )));
                    }
                }

                if let Some(symbol) = symbol {
                    if symbol.ty != param.ty {
                        errors.push(VerifyError::new(format!(
                            "parameter `{}` type id {} does not match symbol type id {}",
                            symbol.name,
                            param.ty.index(),
                            symbol.ty.index()
                        )));
                    }
                }
            }

            if signature.result != function.return_type {
                let name = function_symbol
                    .map(|symbol| symbol.name.clone())
                    .unwrap_or_else(|| format!("fn#{}", function.symbol.index()));
                errors.push(VerifyError::new(format!(
                    "function `{name}` return type {} does not match function signature result {}",
                    type_name(function.return_type, Some(analysis)),
                    type_name(signature.result, Some(analysis))
                )));
            }
        }
        Some(_) => errors.push(VerifyError::new(format!(
            "function type {} is not a function type",
            type_name(function.function_type, Some(analysis))
        ))),
        None => {}
    }

    let summary = verify_block(&function.body, analysis, errors, Some(function.return_type));
    if summary.ty != function.body.ty {
        errors.push(VerifyError::new(format!(
            "function body type {} does not match recorded block type {}",
            type_name(summary.ty, Some(analysis)),
            type_name(function.body.ty, Some(analysis))
        )));
    }
    if summary.ty != function.return_type && summary.ty != TYPE_NEVER {
        let name = function_symbol
            .map(|symbol| symbol.name.clone())
            .unwrap_or_else(|| format!("fn#{}", function.symbol.index()));
        errors.push(VerifyError::new(format!(
            "function `{name}` body type {} must match return type {} or never",
            type_name(summary.ty, Some(analysis)),
            type_name(function.return_type, Some(analysis))
        )));
    }
}

#[derive(Clone, Copy)]
struct BlockSummary {
    ty: TypeId,
}

fn verify_block(
    block: &HirBlock,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) -> BlockSummary {
    expect_type(block.ty, analysis, errors, "block type");

    let mut terminated = false;
    let mut final_stmt_value = None;
    for (index, stmt) in block.statements.iter().enumerate() {
        if terminated {
            errors.push(VerifyError::new(format!(
                "unreachable statement at index {index} in block {}",
                block.span
            )));
            break;
        }

        let is_last = index + 1 == block.statements.len();

        match stmt {
            HirStmt::Let(binding) => {
                let symbol = expect_symbol(binding.symbol, analysis, errors, "let binding");
                let value_ty = verify_expr(&binding.value, analysis, errors, return_type);
                if let Some(symbol) = symbol {
                    if symbol.ty != value_ty {
                        errors.push(VerifyError::new(format!(
                            "let `{}` value type {} does not match symbol type {}",
                            symbol.name,
                            type_name(value_ty, Some(analysis)),
                            type_name(symbol.ty, Some(analysis))
                        )));
                    }
                }
            }
            HirStmt::Discard(expr) => {
                verify_expr(expr, analysis, errors, return_type);
            }
            HirStmt::Call(call) => {
                verify_call_stmt(call, analysis, errors, return_type);
            }
            HirStmt::If(branch) => {
                let summary = verify_if_stmt(branch, analysis, errors, return_type);
                if summary.ty == TYPE_NEVER {
                    terminated = true;
                } else if is_last && block.tail.is_none() {
                    final_stmt_value = Some(summary.ty);
                }
            }
            HirStmt::Return(ret) => {
                verify_return(ret, analysis, errors, return_type);
                terminated = true;
            }
        }
    }

    if terminated && block.tail.is_some() {
        errors.push(VerifyError::new(format!(
            "terminated block {} must not have a tail expression",
            block.span
        )));
    }

    let actual_ty = if terminated {
        TYPE_NEVER
    } else if let Some(tail) = &block.tail {
        verify_expr(tail, analysis, errors, return_type)
    } else if let Some(stmt_ty) = final_stmt_value {
        stmt_ty
    } else {
        TYPE_UNIT
    };

    if block.ty != actual_ty {
        errors.push(VerifyError::new(format!(
            "block {} records type {} but computes {}",
            block.span,
            type_name(block.ty, Some(analysis)),
            type_name(actual_ty, Some(analysis))
        )));
    }

    BlockSummary { ty: actual_ty }
}

fn verify_call_stmt(
    call: &HirCall,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) {
    expect_type(call.result_type, analysis, errors, "call statement result type");
    let actual = verify_call_expr(
        call.callee,
        &call.args,
        call.result_type,
        call.span,
        analysis,
        errors,
        return_type,
    );
    if actual == TYPE_NEVER {
        errors.push(VerifyError::new(format!(
            "call statement at {} must not have never result type",
            call.span
        )));
    }
}

fn verify_if_stmt(
    branch: &HirIf,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) -> BlockSummary {
    expect_type(branch.ty, analysis, errors, "if statement type");
    let cond_ty = verify_expr(&branch.condition, analysis, errors, return_type);
    if cond_ty != TYPE_BOOL {
        errors.push(VerifyError::new(format!(
            "if condition at {} must have type bool, found {}",
            branch.condition.span,
            type_name(cond_ty, Some(analysis))
        )));
    }
    let then_summary = verify_block(&branch.then_branch, analysis, errors, return_type);
    let else_summary = verify_block(&branch.else_branch, analysis, errors, return_type);
    let ty = merge_if_type(
        then_summary.ty,
        else_summary.ty,
        branch.ty,
        branch.span,
        analysis,
        errors,
    );
    BlockSummary { ty }
}

fn verify_return(
    ret: &HirReturn,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) {
    let Some(expected) = return_type else {
        errors.push(VerifyError::new(format!(
            "top-level return is not allowed at {}",
            ret.span
        )));
        return;
    };

    let actual = ret
        .value
        .as_ref()
        .map(|expr| verify_expr(expr, analysis, errors, Some(expected)))
        .unwrap_or(TYPE_UNIT);
    if actual != expected {
        errors.push(VerifyError::new(format!(
            "return at {} has type {} but function expects {}",
            ret.span,
            type_name(actual, Some(analysis)),
            type_name(expected, Some(analysis))
        )));
    }
}

fn verify_expr(
    expr: &HirExpr,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) -> TypeId {
    expect_type(expr.ty, analysis, errors, "expression type");

    let actual_ty = match &expr.kind {
        HirExprKind::Integer(_) => expr.ty,
        HirExprKind::Bool(value) => {
            let _ = value;
            if expr.ty != TYPE_BOOL {
                errors.push(VerifyError::new(format!(
                    "boolean literal at {} must have type bool, found {}",
                    expr.span,
                    type_name(expr.ty, Some(analysis))
                )));
            }
            TYPE_BOOL
        }
        HirExprKind::Block(block) => verify_block(block, analysis, errors, return_type).ty,
        HirExprKind::Symbol(symbol) => {
            expect_symbol(*symbol, analysis, errors, "expression symbol")
                .map(|symbol| symbol.ty)
                .unwrap_or(expr.ty)
        }
        HirExprKind::Binary { op, left, right } => {
            let left_ty = verify_expr(left, analysis, errors, return_type);
            let right_ty = verify_expr(right, analysis, errors, return_type);
            verify_binary_expr(*op, left_ty, right_ty, expr.ty, expr.span, analysis, errors)
        }
        HirExprKind::Call { callee, args } => verify_call_expr(
            *callee,
            args,
            expr.ty,
            expr.span,
            analysis,
            errors,
            return_type,
        ),
    };

    if expr.ty != actual_ty {
        errors.push(VerifyError::new(format!(
            "expression at {} records type {} but computes {}",
            expr.span,
            type_name(expr.ty, Some(analysis)),
            type_name(actual_ty, Some(analysis))
        )));
    }
    actual_ty
}

fn verify_binary_expr(
    op: BinaryOp,
    left_ty: TypeId,
    right_ty: TypeId,
    expr_ty: TypeId,
    span: Span,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
) -> TypeId {
    let expected = match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
            if left_ty != right_ty || left_ty != expr_ty {
                errors.push(VerifyError::new(format!(
                    "arithmetic expression at {} requires matching i32 operands/results, found ({}, {}, {})",
                    span,
                    type_name(left_ty, Some(analysis)),
                    type_name(right_ty, Some(analysis)),
                    type_name(expr_ty, Some(analysis))
                )));
            }
            expr_ty
        }
        BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => {
            if left_ty != right_ty || expr_ty != TYPE_BOOL {
                errors.push(VerifyError::new(format!(
                    "comparison at {} requires matching operands and bool result, found ({}, {}, {})",
                    span,
                    type_name(left_ty, Some(analysis)),
                    type_name(right_ty, Some(analysis)),
                    type_name(expr_ty, Some(analysis))
                )));
            }
            TYPE_BOOL
        }
        BinaryOp::EqualEqual | BinaryOp::BangEqual => {
            if left_ty != right_ty || expr_ty != TYPE_BOOL {
                errors.push(VerifyError::new(format!(
                    "equality at {} requires matching operands and bool result, found ({}, {}, {})",
                    span,
                    type_name(left_ty, Some(analysis)),
                    type_name(right_ty, Some(analysis)),
                    type_name(expr_ty, Some(analysis))
                )));
            }
            TYPE_BOOL
        }
        BinaryOp::AndAnd | BinaryOp::OrOr => {
            if left_ty != TYPE_BOOL || right_ty != TYPE_BOOL || expr_ty != TYPE_BOOL {
                errors.push(VerifyError::new(format!(
                    "logical expression at {} requires bool operands/results, found ({}, {}, {})",
                    span,
                    type_name(left_ty, Some(analysis)),
                    type_name(right_ty, Some(analysis)),
                    type_name(expr_ty, Some(analysis))
                )));
            }
            TYPE_BOOL
        }
    };
    expected
}

fn verify_call_expr(
    callee: SymbolId,
    args: &[HirExpr],
    expr_ty: TypeId,
    span: Span,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    return_type: Option<TypeId>,
) -> TypeId {
    let Some(symbol) = expect_symbol(callee, analysis, errors, "call callee") else {
        for arg in args {
            verify_expr(arg, analysis, errors, return_type);
        }
        return expr_ty;
    };

    match analysis.types.get(symbol.ty.index()) {
        Some(TypeInfo::Function(signature)) => {
            if signature.params.len() != args.len() {
                errors.push(VerifyError::new(format!(
                    "call to `{}` at {} has {} args but signature expects {}",
                    symbol.name,
                    span,
                    args.len(),
                    signature.params.len()
                )));
            }

            for (index, arg) in args.iter().enumerate() {
                let arg_ty = verify_expr(arg, analysis, errors, return_type);
                if let Some(expected) = signature.params.get(index) {
                    if *expected != arg_ty {
                        errors.push(VerifyError::new(format!(
                            "call arg {} to `{}` at {} has type {} but expected {}",
                            index,
                            symbol.name,
                            span,
                            type_name(arg_ty, Some(analysis)),
                            type_name(*expected, Some(analysis))
                        )));
                    }
                }
            }

            if signature.result != expr_ty {
                errors.push(VerifyError::new(format!(
                    "call to `{}` at {} returns {} but expression records {}",
                    symbol.name,
                    span,
                    type_name(signature.result, Some(analysis)),
                    type_name(expr_ty, Some(analysis))
                )));
            }
            signature.result
        }
        Some(_) => {
            errors.push(VerifyError::new(format!(
                "callee `{}` at {} does not have a function type",
                symbol.name, span
            )));
            for arg in args {
                verify_expr(arg, analysis, errors, return_type);
            }
            expr_ty
        }
        None => expr_ty,
    }
}

fn merge_if_type(
    then_ty: TypeId,
    else_ty: TypeId,
    expr_ty: TypeId,
    span: Span,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
) -> TypeId {
    let actual = if then_ty == TYPE_NEVER && else_ty == TYPE_NEVER {
        TYPE_NEVER
    } else if then_ty == TYPE_NEVER {
        else_ty
    } else if else_ty == TYPE_NEVER {
        then_ty
    } else if then_ty == else_ty {
        then_ty
    } else {
        errors.push(VerifyError::new(format!(
            "if expression at {} has incompatible branch types {} and {}",
            span,
            type_name(then_ty, Some(analysis)),
            type_name(else_ty, Some(analysis))
        )));
        expr_ty
    };

    if actual != expr_ty {
        errors.push(VerifyError::new(format!(
            "if expression at {} records type {} but branches merge to {}",
            span,
            type_name(expr_ty, Some(analysis)),
            type_name(actual, Some(analysis))
        )));
    }
    actual
}

fn expect_symbol<'a>(
    symbol: SymbolId,
    analysis: &'a Analysis,
    errors: &mut Vec<VerifyError>,
    context: &str,
) -> Option<&'a aster_sema::Symbol> {
    match analysis.symbols.get(symbol.index()) {
        Some(symbol) => Some(symbol),
        None => {
            errors.push(VerifyError::new(format!(
                "{context} symbol id {} is out of range",
                symbol.index()
            )));
            None
        }
    }
}

fn expect_type(
    ty: TypeId,
    analysis: &Analysis,
    errors: &mut Vec<VerifyError>,
    context: &str,
) -> bool {
    if analysis.types.get(ty.index()).is_some() {
        true
    } else {
        errors.push(VerifyError::new(format!(
            "{context} type id {} is out of range",
            ty.index()
        )));
        false
    }
}

fn pretty_print_function(out: &mut String, function: &HirFunction, analysis: Option<&Analysis>) {
    let name = symbol_name(function.symbol, analysis, "fn");
    let params = function
        .params
        .iter()
        .map(|param| {
            format!(
                "{}: {}",
                symbol_name(param.symbol, analysis, "p"),
                type_name(param.ty, analysis)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "fn {name}({params}) -> {} [fnty={}]",
        type_name(function.return_type, analysis),
        type_name(function.function_type, analysis)
    );
    format_block(out, &function.body, analysis, 0);
}

fn pretty_print_top_level(out: &mut String, block: &HirBlock, analysis: Option<&Analysis>) {
    let _ = writeln!(out, "top_level -> {}", type_name(block.ty, analysis));
    format_block(out, block, analysis, 0);
}

fn format_block(out: &mut String, block: &HirBlock, analysis: Option<&Analysis>, indent: usize) {
    write_indent(out, indent);
    let _ = writeln!(out, "block [type={}] {{", type_name(block.ty, analysis));

    for stmt in &block.statements {
        match stmt {
            HirStmt::Let(binding) => {
                write_indent(out, indent + 2);
                let _ = writeln!(
                    out,
                    "let {} = {};",
                    symbol_name(binding.symbol, analysis, "s"),
                    format_expr(&binding.value, analysis)
                );
            }
            HirStmt::Discard(expr) => {
                write_indent(out, indent + 2);
                let _ = writeln!(out, "discard {};", format_expr(expr, analysis));
            }
            HirStmt::Call(call) => {
                write_indent(out, indent + 2);
                let _ = writeln!(out, "{};", format_call(call, analysis));
            }
            HirStmt::If(branch) => {
                write_indent(out, indent + 2);
                let _ = writeln!(
                    out,
                    "if {} -> {}",
                    format_expr(&branch.condition, analysis),
                    type_name(branch.ty, analysis)
                );
                format_block(out, &branch.then_branch, analysis, indent + 4);
                write_indent(out, indent + 2);
                let _ = writeln!(out, "else");
                format_block(out, &branch.else_branch, analysis, indent + 4);
            }
            HirStmt::Return(ret) => {
                write_indent(out, indent + 2);
                match &ret.value {
                    Some(value) => {
                        let _ = writeln!(out, "return {};", format_expr(value, analysis));
                    }
                    None => {
                        let _ = writeln!(out, "return;");
                    }
                }
            }
        }
    }

    if let Some(tail) = &block.tail {
        write_indent(out, indent + 2);
        let _ = writeln!(out, "tail {};", format_expr(tail, analysis));
    }

    write_indent(out, indent);
    let _ = writeln!(out, "}}");
}

fn format_expr(expr: &HirExpr, analysis: Option<&Analysis>) -> String {
    match &expr.kind {
        HirExprKind::Integer(value) => format!("{value}: {}", type_name(expr.ty, analysis)),
        HirExprKind::Bool(value) => format!("{value}: {}", type_name(expr.ty, analysis)),
        HirExprKind::Symbol(symbol) => {
            format!("{}: {}", symbol_name(*symbol, analysis, "s"), type_name(expr.ty, analysis))
        }
        HirExprKind::Block(block) => format!("block_expr {}", format_inline_block(block, analysis)),
        HirExprKind::Binary { op, left, right } => format!(
            "({:?} {} {}) : {}",
            op,
            format_expr(left, analysis),
            format_expr(right, analysis),
            type_name(expr.ty, analysis)
        ),
        HirExprKind::Call { callee, args } => {
            let args = args
                .iter()
                .map(|arg| format_expr(arg, analysis))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "call {}({args}) : {}",
                symbol_name(*callee, analysis, "s"),
                type_name(expr.ty, analysis)
            )
        }
    }
}

fn format_inline_block(block: &HirBlock, analysis: Option<&Analysis>) -> String {
    let mut parts = Vec::new();

    for stmt in &block.statements {
        match stmt {
            HirStmt::Let(binding) => parts.push(format!(
                "let {} = {}",
                symbol_name(binding.symbol, analysis, "s"),
                format_expr(&binding.value, analysis)
            )),
            HirStmt::Discard(expr) => {
                parts.push(format!("discard {}", format_expr(expr, analysis)))
            }
            HirStmt::Call(call) => parts.push(format_call(call, analysis)),
            HirStmt::If(branch) => parts.push(format!(
                "if {} -> {} then {} else {}",
                format_expr(&branch.condition, analysis),
                type_name(branch.ty, analysis),
                format_inline_block(&branch.then_branch, analysis),
                format_inline_block(&branch.else_branch, analysis)
            )),
            HirStmt::Return(ret) => match &ret.value {
                Some(value) => parts.push(format!("return {}", format_expr(value, analysis))),
                None => parts.push("return".into()),
            },
        }
    }

    if let Some(tail) = &block.tail {
        parts.push(format!("tail {}", format_expr(tail, analysis)));
    }

    format!("[type={}] {}", type_name(block.ty, analysis), parts.join("; "))
}

fn format_call(call: &HirCall, analysis: Option<&Analysis>) -> String {
    let args = call
        .args
        .iter()
        .map(|arg| format_expr(arg, analysis))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "call {}({args}) -> {}",
        symbol_name(call.callee, analysis, "s"),
        type_name(call.result_type, analysis)
    )
}

fn symbol_name(symbol: SymbolId, analysis: Option<&Analysis>, fallback_prefix: &str) -> String {
    if let Some(analysis) = analysis {
        if let Some(symbol) = analysis.symbols.get(symbol.index()) {
            return symbol.name.clone();
        }
    }
    format!("{fallback_prefix}#{}", symbol.index())
}

fn type_name(ty: TypeId, analysis: Option<&Analysis>) -> String {
    if let Some(analysis) = analysis {
        if analysis.types.get(ty.index()).is_some() {
            return analysis.type_name(ty);
        }
    }
    format!("t{}", ty.index())
}

fn write_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HirBlock, HirCall, HirExpr, HirExprKind, HirFunction, HirIf, HirParam, HirProgram,
        HirReturn, HirStmt, lower, pretty_print_program_with_analysis, verify_program,
    };
    use aster_parser::parse;
    use aster_sema::{TYPE_BOOL, TYPE_I32, TYPE_NEVER, TYPE_UNIT, analyze};
    use aster_span::Span;

    #[test]
    fn lowers_functions_and_top_level() {
        let parsed = parse(
            "fn max(a: i32, b: i32) -> i32 { if a >= b { a } else { b } }\nlet answer = max(40, 2); answer;",
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);

        let hir = lower(&parsed.program, &analysis);
        assert_eq!(hir.functions.len(), 1);
        assert_eq!(hir.top_level.ty, TYPE_I32);
        assert_eq!(hir.functions[0].params.len(), 2);
        assert!(verify_program(&hir, &analysis).is_ok());
    }

    #[test]
    fn lowers_if_expression_with_bool_condition() {
        let parsed = parse("fn choose(flag: bool) -> i32 { if flag { 1 } else { 2 } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        assert!(hir.functions[0].body.tail.is_none());
        let HirStmt::If(HirIf { condition, .. }) = &hir.functions[0].body.statements[0] else {
            panic!("expected final if statement");
        };
        assert_eq!(condition.ty, TYPE_BOOL);
    }

    #[test]
    fn lowers_explicit_return_statements() {
        let parsed = parse("fn add(a: i32, b: i32) -> i32 { return a + b; }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        assert_eq!(hir.functions[0].function_type, analysis.symbol(hir.functions[0].symbol).ty);
        assert_eq!(hir.functions[0].body.ty, TYPE_NEVER);
        assert!(matches!(hir.functions[0].body.statements[0], HirStmt::Return(_)));
        assert!(verify_program(&hir, &analysis).is_ok());
    }

    #[test]
    fn pretty_printer_renders_normalized_symbolic_hir() {
        let parsed = parse("fn add(a: i32, b: i32) -> i32 { let sum = a + b; sum }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        let rendered = pretty_print_program_with_analysis(&hir, &analysis);
        assert!(rendered.contains("fn add(a: i32, b: i32) -> i32"));
        assert!(rendered.contains("block [type=i32]"));
        assert!(rendered.contains("let sum ="));
        assert!(rendered.contains("tail sum: i32;"));
    }

    #[test]
    fn lowers_statement_position_calls_as_call_statements() {
        let parsed = parse("fn ping(a: i32) -> i32 { a }\nfn run() -> i32 { ping(1); 0 }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        assert!(matches!(hir.functions[1].body.statements[0], HirStmt::Call(_)));
        let rendered = pretty_print_program_with_analysis(&hir, &analysis);
        assert!(rendered.contains("call ping(1: i32) -> i32;"));
    }

    #[test]
    fn lowers_dead_pure_expression_statements_as_discards() {
        let parsed = parse("fn run(a: i32, b: i32) -> i32 { a + b; 0 }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        assert!(matches!(hir.functions[0].body.statements[0], HirStmt::Discard(_)));
        let rendered = pretty_print_program_with_analysis(&hir, &analysis);
        assert!(rendered.contains("discard (Add a: i32 b: i32) : i32;"));
    }

    #[test]
    fn lowers_nested_if_expression_as_block_expr() {
        let parsed = parse("fn choose(flag: bool, x: i32) -> i32 { let y = if flag { x } else { 0 }; y }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        let HirStmt::Let(binding) = &hir.functions[0].body.statements[0] else {
            panic!("expected let binding");
        };
        let HirExprKind::Block(block) = &binding.value.kind else {
            panic!("expected block expr wrapper for nested if");
        };
        assert!(matches!(block.statements[0], HirStmt::If(_)));
        assert!(block.tail.is_none());
    }

    #[test]
    fn verifier_rejects_tail_in_terminated_block() {
        let parsed = parse("fn add(a: i32) -> i32 { a }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let function = &parsed.program.items[0];
        let aster_ast::Item::Function(function_decl) = function else {
            panic!("expected function");
        };
        let resolved = analysis.function_at(function_decl.span).expect("resolved function");
        let program = HirProgram {
            functions: vec![HirFunction {
                symbol: resolved.symbol,
                function_type: resolved.function_type,
                params: vec![HirParam {
                    symbol: resolved.param_symbols[0],
                    ty: TYPE_I32,
                }],
                return_type: resolved.return_type,
                body: HirBlock {
                    statements: vec![HirStmt::Return(HirReturn {
                        value: Some(HirExpr {
                            kind: HirExprKind::Symbol(resolved.param_symbols[0]),
                            ty: TYPE_I32,
                            span: Span::default(),
                        }),
                        span: Span::default(),
                    })],
                    tail: Some(Box::new(HirExpr {
                        kind: HirExprKind::Symbol(resolved.param_symbols[0]),
                        ty: TYPE_I32,
                        span: Span::default(),
                    })),
                    ty: TYPE_NEVER,
                    span: Span::default(),
                },
                span: function_decl.span,
            }],
            top_level: HirBlock {
                statements: vec![],
                tail: None,
                ty: TYPE_UNIT,
                span: Span::default(),
            },
        };

        let errors = verify_program(&program, &analysis).expect_err("expected verifier failure");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("must not have a tail expression")));
    }

    #[test]
    fn verifier_rejects_mismatched_call_result_type() {
        let parsed = parse("fn add(a: i32, b: i32) -> i32 { a + b }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower(&parsed.program, &analysis);
        let function = &hir.functions[0];
        let bad_program = HirProgram {
            functions: vec![HirFunction {
                symbol: function.symbol,
                function_type: function.function_type,
                params: function.params.clone(),
                return_type: function.return_type,
                body: HirBlock {
                    statements: vec![HirStmt::Call(HirCall {
                        callee: function.symbol,
                        args: vec![
                            HirExpr {
                                kind: HirExprKind::Integer("1".into()),
                                ty: TYPE_I32,
                                span: Span::default(),
                            },
                            HirExpr {
                                kind: HirExprKind::Integer("2".into()),
                                ty: TYPE_I32,
                                span: Span::default(),
                            },
                        ],
                        result_type: TYPE_BOOL,
                        span: Span::default(),
                    })],
                    tail: Some(Box::new(HirExpr {
                        kind: HirExprKind::Integer("0".into()),
                        ty: TYPE_I32,
                        span: Span::default(),
                    })),
                    ty: TYPE_I32,
                    span: Span::default(),
                },
                span: function.span,
            }],
            top_level: HirBlock {
                statements: vec![],
                tail: None,
                ty: TYPE_UNIT,
                span: Span::default(),
            },
        };

        let errors = verify_program(&bad_program, &analysis).expect_err("expected verifier failure");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("returns i32 but expression records bool")));
    }
}
