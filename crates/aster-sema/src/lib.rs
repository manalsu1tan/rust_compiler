use aster_ast::{BinaryOp, Block, Expr, FunctionDecl, Item, Program, ReturnStmt, Stmt, TypeRef};
use aster_diag::Diagnostic;
use aster_span::Span;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SymbolId(u32);

impl SymbolId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeId(u32);

impl TypeId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

pub const TYPE_ERROR: TypeId = TypeId(0);
pub const TYPE_UNIT: TypeId = TypeId(1);
pub const TYPE_BOOL: TypeId = TypeId(2);
pub const TYPE_I32: TypeId = TypeId(3);
pub const TYPE_NEVER: TypeId = TypeId(4);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeInfo {
    Error,
    Unit,
    Bool,
    I32,
    Never,
    Function(FunctionType),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Param,
    Local,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    pub ty: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedExpr {
    pub span: Span,
    pub ty: TypeId,
    pub symbol: Option<SymbolId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedLet {
    pub symbol: SymbolId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFunction {
    pub symbol: SymbolId,
    pub span: Span,
    pub param_symbols: Vec<SymbolId>,
    pub function_type: TypeId,
    pub return_type: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedBlock {
    pub span: Span,
    pub ty: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticModel {
    pub exprs: Vec<ResolvedExpr>,
    pub lets: Vec<ResolvedLet>,
    pub functions: Vec<ResolvedFunction>,
    pub blocks: Vec<ResolvedBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Analysis {
    pub diagnostics: Vec<Diagnostic>,
    pub symbols: Vec<Symbol>,
    pub types: Vec<TypeInfo>,
    pub model: SemanticModel,
}

impl Analysis {
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    pub fn format_symbol_table(&self) -> String {
        let mut lines = Vec::new();
        for symbol in &self.symbols {
            lines.push(format!(
                "#{} {} : {} ({:?})",
                symbol.id.index(),
                symbol.name,
                self.type_name(symbol.ty),
                symbol.kind
            ));
        }
        lines.join("\n")
    }

    pub fn type_name(&self, id: TypeId) -> String {
        match &self.types[id.index()] {
            TypeInfo::Error => "<error>".into(),
            TypeInfo::Unit => "unit".into(),
            TypeInfo::Bool => "bool".into(),
            TypeInfo::I32 => "i32".into(),
            TypeInfo::Never => "never".into(),
            TypeInfo::Function(func) => {
                let params = func
                    .params
                    .iter()
                    .map(|param| self.type_name(*param))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("fn({params}) -> {}", self.type_name(func.result))
            }
        }
    }

    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.index()]
    }

    pub fn expr_type_at(&self, span: Span) -> Option<TypeId> {
        self.model
            .exprs
            .iter()
            .find(|expr| expr.span == span)
            .map(|expr| expr.ty)
    }

    pub fn expr_symbol_at(&self, span: Span) -> Option<SymbolId> {
        self.model
            .exprs
            .iter()
            .find(|expr| expr.span == span)
            .and_then(|expr| expr.symbol)
    }

    pub fn let_symbol_at(&self, span: Span) -> Option<SymbolId> {
        self.model
            .lets
            .iter()
            .find(|binding| binding.span == span)
            .map(|binding| binding.symbol)
    }

    pub fn function_at(&self, span: Span) -> Option<&ResolvedFunction> {
        self.model.functions.iter().find(|function| function.span == span)
    }

    pub fn block_type_at(&self, span: Span) -> Option<TypeId> {
        self.model
            .blocks
            .iter()
            .find(|block| block.span == span)
            .map(|block| block.ty)
    }
}

pub fn analyze(program: &Program) -> Analysis {
    Analyzer::new().analyze_program(program)
}

struct Analyzer {
    diagnostics: Vec<Diagnostic>,
    symbols: Vec<Symbol>,
    types: Vec<TypeInfo>,
    scopes: Vec<HashMap<String, SymbolId>>,
    function_returns: Vec<TypeId>,
    model: SemanticModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockSummary {
    ty: TypeId,
    terminated: bool,
}

impl Analyzer {
    fn new() -> Self {
        Self {
            diagnostics: Vec::new(),
            symbols: Vec::new(),
            types: vec![
                TypeInfo::Error,
                TypeInfo::Unit,
                TypeInfo::Bool,
                TypeInfo::I32,
                TypeInfo::Never,
            ],
            scopes: vec![HashMap::new()],
            function_returns: Vec::new(),
            model: SemanticModel {
                exprs: Vec::new(),
                lets: Vec::new(),
                functions: Vec::new(),
                blocks: Vec::new(),
            },
        }
    }

    fn analyze_program(mut self, program: &Program) -> Analysis {
        for item in &program.items {
            if let Item::Function(function) = item {
                self.declare_function(function);
            }
        }

        for item in &program.items {
            match item {
                Item::Function(function) => self.analyze_function(function),
                Item::Let(decl) => self.analyze_let(decl),
                Item::Expr(expr) => {
                    self.analyze_expr(expr);
                }
            }
        }

        Analysis {
            diagnostics: self.diagnostics,
            symbols: self.symbols,
            types: self.types,
            model: self.model,
        }
    }

    fn declare_function(&mut self, function: &FunctionDecl) {
        if self.current_scope().contains_key(&function.name) {
            self.diagnostics.push(
                Diagnostic::error(format!("duplicate function `{}`", function.name))
                    .with_label(function.span, "name already defined in this scope"),
            );
            return;
        }

        let params = function
            .params
            .iter()
            .map(|param| self.resolve_type_ref(&param.ty))
            .collect::<Vec<_>>();
        let result = self.resolve_type_ref(&function.return_type);
        let ty = self.intern_type(TypeInfo::Function(FunctionType { params, result }));
        self.define_symbol(function.name.clone(), SymbolKind::Function, ty);
    }

    fn analyze_function(&mut self, function: &FunctionDecl) {
        let Some(symbol) = self.lookup_symbol(&function.name) else {
            return;
        };
        let ty = self.symbols[symbol.index()].ty;
        let Some(TypeInfo::Function(signature)) = self.types.get(ty.index()).cloned() else {
            return;
        };

        self.push_scope();
        let mut param_symbols = Vec::new();
        for (param, param_ty) in function.params.iter().zip(signature.params.iter().copied()) {
            if self.current_scope().contains_key(&param.name) {
                self.diagnostics.push(
                    Diagnostic::error(format!("duplicate parameter `{}`", param.name))
                        .with_label(param.span, "parameter name already used"),
                );
                continue;
            }
            let param_symbol = self.define_symbol(param.name.clone(), SymbolKind::Param, param_ty);
            param_symbols.push(param_symbol);
        }

        self.model.functions.push(ResolvedFunction {
            symbol,
            span: function.span,
            param_symbols,
            function_type: ty,
            return_type: signature.result,
        });

        self.function_returns.push(signature.result);
        let body = self.analyze_block(&function.body);
        self.function_returns.pop();
        self.pop_scope();

        if body.ty != signature.result && body.ty != TYPE_ERROR && body.ty != TYPE_NEVER {
            self.diagnostics.push(
                Diagnostic::error(format!("function `{}` has wrong return type", function.name))
                    .with_label(
                        function.body.span,
                        format!(
                            "expected {}, found {}",
                            self.type_name(signature.result),
                            self.type_name(body.ty)
                        ),
                    ),
            );
        }
    }

    fn analyze_let(&mut self, decl: &aster_ast::LetDecl) {
        let value_ty = self.analyze_expr(&decl.value);
        if self.current_scope().contains_key(&decl.name) {
            self.diagnostics.push(
                Diagnostic::error(format!("duplicate binding `{}`", decl.name))
                    .with_label(decl.span, "name already defined in this scope"),
            );
            return;
        }

        let symbol = self.define_symbol(decl.name.clone(), SymbolKind::Local, value_ty);
        self.model.lets.push(ResolvedLet {
            symbol,
            span: decl.span,
        });
    }

    fn analyze_block(&mut self, block: &Block) -> BlockSummary {
        self.push_scope();
        let mut terminated = false;
        for stmt in &block.statements {
            if terminated {
                break;
            }
            match stmt {
                Stmt::Let(decl) => self.analyze_let(decl),
                Stmt::Expr(expr) => {
                    self.analyze_expr(expr);
                }
                Stmt::Return(ret) => {
                    self.analyze_return(ret);
                    terminated = true;
                }
            }
        }

        let result = if terminated {
            TYPE_NEVER
        } else {
            block
                .tail
                .as_deref()
                .map(|expr| self.analyze_expr(expr))
                .unwrap_or(TYPE_UNIT)
        };
        self.model.blocks.push(ResolvedBlock {
            span: block.span,
            ty: result,
        });
        self.pop_scope();
        BlockSummary {
            ty: result,
            terminated,
        }
    }

    fn analyze_return(&mut self, ret: &ReturnStmt) {
        let Some(expected) = self.function_returns.last().copied() else {
            self.diagnostics.push(
                Diagnostic::error("`return` used outside of a function")
                    .with_label(ret.span, "returns are only valid inside function bodies"),
            );
            return;
        };

        let actual = ret
            .value
            .as_ref()
            .map(|expr| self.analyze_expr(expr))
            .unwrap_or(TYPE_UNIT);

        if actual != expected && actual != TYPE_ERROR {
            self.diagnostics.push(
                Diagnostic::error("return type mismatch").with_label(
                    ret.span,
                    format!(
                        "expected {}, found {}",
                        self.type_name(expected),
                        self.type_name(actual)
                    ),
                ),
            );
        }
    }

    fn analyze_expr(&mut self, expr: &Expr) -> TypeId {
        let (ty, symbol) = match expr {
            Expr::Integer { .. } => (TYPE_I32, None),
            Expr::Bool { .. } => (TYPE_BOOL, None),
            Expr::Ident { name, span } => match self.lookup_symbol(name) {
                Some(symbol) => (self.symbols[symbol.index()].ty, Some(symbol)),
                None => {
                    self.diagnostics.push(
                        Diagnostic::error(format!("undefined name `{name}`"))
                            .with_label(*span, "not found in the current scope"),
                    );
                    (TYPE_ERROR, None)
                }
            },
            Expr::Binary {
                left,
                op,
                right,
                span,
            } => {
                let left_ty = self.analyze_expr(left);
                let right_ty = self.analyze_expr(right);
                let ty = self.check_binary(*op, left_ty, right_ty, *span);
                (ty, None)
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                span,
            } => {
                let condition_ty = self.analyze_expr(condition);
                if condition_ty != TYPE_BOOL && condition_ty != TYPE_ERROR {
                    self.diagnostics.push(
                        Diagnostic::error("if condition must be bool")
                            .with_label(condition.span(), format!("found {}", self.type_name(condition_ty))),
                    );
                }
                let then_ty = self.analyze_block(then_branch).ty;
                let else_ty = self.analyze_block(else_branch).ty;
                let ty = self.check_if_branches(then_ty, else_ty, *span);
                (ty, None)
            }
            Expr::Call { callee, args, span } => {
                let callee_ty = self.analyze_expr(callee);
                let arg_types = args
                    .iter()
                    .map(|arg| self.analyze_expr(arg))
                    .collect::<Vec<_>>();
                let ty = self.check_call(callee_ty, &arg_types, *span);
                (ty, None)
            }
        };

        self.model.exprs.push(ResolvedExpr {
            span: expr.span(),
            ty,
            symbol,
        });
        ty
    }

    fn check_binary(&mut self, op: BinaryOp, left: TypeId, right: TypeId, span: Span) -> TypeId {
        if left == TYPE_ERROR || right == TYPE_ERROR {
            return TYPE_ERROR;
        }

        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                if left != TYPE_I32 || right != TYPE_I32 {
                    self.diagnostics.push(
                        Diagnostic::error(format!("operator `{:?}` expects i32 operands", op))
                            .with_label(
                                span,
                                format!(
                                    "found {} and {}",
                                    self.type_name(left),
                                    self.type_name(right)
                                ),
                            ),
                    );
                    TYPE_ERROR
                } else {
                    TYPE_I32
                }
            }
            BinaryOp::Less
            | BinaryOp::LessEqual
            | BinaryOp::Greater
            | BinaryOp::GreaterEqual => {
                if left != TYPE_I32 || right != TYPE_I32 {
                    self.diagnostics.push(
                        Diagnostic::error(format!("operator `{:?}` expects i32 operands", op))
                            .with_label(
                                span,
                                format!(
                                    "found {} and {}",
                                    self.type_name(left),
                                    self.type_name(right)
                                ),
                            ),
                    );
                    TYPE_ERROR
                } else {
                    TYPE_BOOL
                }
            }
            BinaryOp::EqualEqual | BinaryOp::BangEqual => {
                if left != right || !matches!(left, TYPE_I32 | TYPE_BOOL) {
                    self.diagnostics.push(
                        Diagnostic::error(format!("operator `{:?}` expects matching scalar operands", op))
                            .with_label(
                                span,
                                format!(
                                    "found {} and {}",
                                    self.type_name(left),
                                    self.type_name(right)
                                ),
                            ),
                    );
                    TYPE_ERROR
                } else {
                    TYPE_BOOL
                }
            }
            BinaryOp::AndAnd | BinaryOp::OrOr => {
                if left != TYPE_BOOL || right != TYPE_BOOL {
                    self.diagnostics.push(
                        Diagnostic::error(format!("operator `{:?}` expects bool operands", op))
                            .with_label(
                                span,
                                format!(
                                    "found {} and {}",
                                    self.type_name(left),
                                    self.type_name(right)
                                ),
                            ),
                    );
                    TYPE_ERROR
                } else {
                    TYPE_BOOL
                }
            }
        }
    }

    fn check_if_branches(&mut self, then_ty: TypeId, else_ty: TypeId, span: Span) -> TypeId {
        if then_ty == TYPE_ERROR || else_ty == TYPE_ERROR {
            return TYPE_ERROR;
        }
        if then_ty == TYPE_NEVER {
            return else_ty;
        }
        if else_ty == TYPE_NEVER {
            return then_ty;
        }
        if then_ty != else_ty {
            self.diagnostics.push(
                Diagnostic::error("if branches must have the same type").with_label(
                    span,
                    format!(
                        "then branch is {}, else branch is {}",
                        self.type_name(then_ty),
                        self.type_name(else_ty)
                    ),
                ),
            );
            TYPE_ERROR
        } else {
            then_ty
        }
    }

    fn check_call(&mut self, callee_ty: TypeId, arg_types: &[TypeId], span: Span) -> TypeId {
        if callee_ty == TYPE_ERROR {
            return TYPE_ERROR;
        }

        let Some(TypeInfo::Function(function)) = self.types.get(callee_ty.index()).cloned() else {
            self.diagnostics.push(
                Diagnostic::error("attempted to call a non-function value")
                    .with_label(span, format!("callee has type {}", self.type_name(callee_ty))),
            );
            return TYPE_ERROR;
        };

        if function.params.len() != arg_types.len() {
            self.diagnostics.push(
                Diagnostic::error("incorrect number of call arguments").with_label(
                    span,
                    format!(
                        "expected {}, found {}",
                        function.params.len(),
                        arg_types.len()
                    ),
                ),
            );
            return TYPE_ERROR;
        }

        for (index, (expected, actual)) in function.params.iter().zip(arg_types).enumerate() {
            if *expected != *actual && *actual != TYPE_ERROR {
                self.diagnostics.push(
                    Diagnostic::error(format!("type mismatch in argument {}", index + 1))
                        .with_label(
                            span,
                            format!(
                                "expected {}, found {}",
                                self.type_name(*expected),
                                self.type_name(*actual)
                            ),
                        ),
                );
                return TYPE_ERROR;
            }
        }

        function.result
    }

    fn define_symbol(&mut self, name: String, kind: SymbolKind, ty: TypeId) -> SymbolId {
        let id = SymbolId(self.symbols.len() as u32);
        self.current_scope().insert(name.clone(), id);
        self.symbols.push(Symbol { id, name, kind, ty });
        id
    }

    fn resolve_type_ref(&mut self, ty: &TypeRef) -> TypeId {
        match ty.name.as_str() {
            "i32" => TYPE_I32,
            "bool" => TYPE_BOOL,
            "unit" => TYPE_UNIT,
            other => {
                self.diagnostics.push(
                    Diagnostic::error(format!("unknown type `{other}`"))
                        .with_label(ty.span, "type is not defined"),
                );
                TYPE_ERROR
            }
        }
    }

    fn intern_type(&mut self, ty: TypeInfo) -> TypeId {
        if let Some(index) = self.types.iter().position(|existing| *existing == ty) {
            return TypeId(index as u32);
        }
        let id = TypeId(self.types.len() as u32);
        self.types.push(ty);
        id
    }

    fn type_name(&self, ty: TypeId) -> String {
        match &self.types[ty.index()] {
            TypeInfo::Error => "<error>".into(),
            TypeInfo::Unit => "unit".into(),
            TypeInfo::Bool => "bool".into(),
            TypeInfo::I32 => "i32".into(),
            TypeInfo::Never => "never".into(),
            TypeInfo::Function(function) => {
                let params = function
                    .params
                    .iter()
                    .map(|param| self.type_name(*param))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("fn({params}) -> {}", self.type_name(function.result))
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn current_scope(&mut self) -> &mut HashMap<String, SymbolId> {
        self.scopes.last_mut().expect("at least one scope")
    }

    fn lookup_symbol(&self, name: &str) -> Option<SymbolId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::{TYPE_BOOL, TYPE_I32, TYPE_NEVER, analyze};
    use aster_ast::Item;
    use aster_parser::parse;

    #[test]
    fn resolves_let_bindings_to_i32() {
        let parsed = parse(
            "fn add(a: i32, b: i32) -> i32 { if a < b { b } else { a } }\nlet answer = add(40, 2); answer;",
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        assert_eq!(analysis.type_name(analysis.symbols.last().expect("symbol").ty), "i32");
    }

    #[test]
    fn records_function_resolution_metadata() {
        let parsed = parse("fn id(flag: bool) -> bool { flag }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let Item::Function(function_decl) = &parsed.program.items[0] else {
            panic!("expected function item");
        };
        let function = analysis
            .function_at(function_decl.span)
            .expect("function");
        assert_eq!(function.param_symbols.len(), 1);
    }

    #[test]
    fn reports_undefined_names() {
        let parsed = parse("missing;");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("undefined name"));
    }

    #[test]
    fn reports_type_mismatch_for_function_call() {
        let parsed = parse("fn add(a: i32, b: i32) -> i32 { a + b }\nadd(true, 1);");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("type mismatch"));
    }

    #[test]
    fn records_function_and_local_symbol_ids() {
        let parsed = parse("fn id(flag: bool) -> bool { if flag { true } else { false } }\nlet value = false; value;");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        assert_eq!(analysis.symbols[0].name, "id");
        assert_eq!(analysis.symbols[1].name, "flag");
        assert_eq!(analysis.symbols[2].name, "value");
        assert_eq!(analysis.symbols[2].ty, TYPE_BOOL);
        assert_eq!(analysis.model.exprs.last().expect("expr").ty, TYPE_BOOL);
        assert_eq!(analysis.type_name(TYPE_I32), "i32");
    }

    #[test]
    fn reports_wrong_function_return_type() {
        let parsed = parse("fn bad() -> i32 { false }");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("wrong return type"));
    }

    #[test]
    fn reports_non_bool_if_condition() {
        let parsed = parse("fn bad() -> i32 { if 1 { 2 } else { 3 } }");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("if condition"));
    }

    #[test]
    fn reports_mismatched_if_branch_types() {
        let parsed = parse("fn bad(flag: bool) -> i32 { if flag { 1 } else { false } }");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("if branches"));
    }

    #[test]
    fn accepts_explicit_return_statements() {
        let parsed = parse("fn add(a: i32, b: i32) -> i32 { return a + b; }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let Item::Function(function_decl) = &parsed.program.items[0] else {
            panic!("expected function");
        };
        let function = analysis.function_at(function_decl.span).expect("function");
        assert_eq!(function.return_type, TYPE_I32);
        assert_eq!(analysis.block_type_at(function_decl.body.span), Some(TYPE_NEVER));
    }

    #[test]
    fn reports_return_type_mismatch() {
        let parsed = parse("fn bad() -> i32 { return false; }");
        let analysis = analyze(&parsed.program);
        assert_eq!(analysis.diagnostics.len(), 1);
        assert!(analysis.diagnostics[0].message.contains("return type mismatch"));
    }

    #[test]
    fn allows_diverging_if_branch_to_coerce() {
        let parsed = parse("fn choose(flag: bool) -> i32 { if flag { return 1; } else { 2 } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        assert_eq!(analysis.type_name(TYPE_NEVER), "never");
    }
}
