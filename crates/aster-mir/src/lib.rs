use aster_ast::BinaryOp;
use aster_hir::{HirBlock, HirCall, HirExpr, HirExprKind, HirFunction, HirIf, HirProgram, HirStmt};
use aster_sema::{Analysis, SymbolId, TypeId, TYPE_NEVER, TYPE_UNIT};
use std::fmt::Write as _;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    pub top_level: MirFunction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirFunction {
    pub symbol: Option<SymbolId>,
    pub function_type: Option<TypeId>,
    pub params: Vec<LocalId>,
    pub return_type: TypeId,
    pub locals: Vec<LocalDecl>,
    pub blocks: Vec<BasicBlock>,
    pub entry: BlockId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalDecl {
    pub id: LocalId,
    pub symbol: Option<SymbolId>,
    pub ty: TypeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasicBlock {
    pub id: BlockId,
    pub statements: Vec<Statement>,
    pub terminator: Terminator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    Assign { target: LocalId, value: Rvalue },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rvalue {
    Use(Operand),
    Binary {
        op: BinaryOp,
        left: Operand,
        right: Operand,
    },
    Call {
        callee: SymbolId,
        args: Vec<Operand>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    Local(LocalId),
    Integer(String),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminator {
    Goto(BlockId),
    Branch {
        cond: Operand,
        then_block: BlockId,
        else_block: BlockId,
    },
    Return(Option<Operand>),
    Unreachable,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassChange {
    Changed,
    NoChange,
}

impl PassChange {
    fn from_bool(changed: bool) -> Self {
        if changed {
            Self::Changed
        } else {
            Self::NoChange
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassRunReport {
    pub pass_name: String,
    pub changed_functions: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassManagerError {
    pub stage: String,
    pub verifier_errors: Vec<VerifyError>,
}

impl PassManagerError {
    fn new(stage: impl Into<String>, verifier_errors: Vec<VerifyError>) -> Self {
        Self {
            stage: stage.into(),
            verifier_errors,
        }
    }
}

pub trait MirPass {
    fn name(&self) -> &'static str;
    fn run_on_function(&mut self, function: &mut MirFunction) -> PassChange;
}

#[derive(Default)]
pub struct MirPassManager {
    passes: Vec<Box<dyn MirPass>>,
}

impl MirPassManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_pass(&mut self, pass: impl MirPass + 'static) {
        self.passes.push(Box::new(pass));
    }

    pub fn run_program(
        &mut self,
        program: &mut MirProgram,
    ) -> Result<Vec<PassRunReport>, PassManagerError> {
        verify_program(program).map_err(|errors| PassManagerError::new("pre-pass verification", errors))?;

        let mut reports = Vec::new();
        for pass in &mut self.passes {
            let mut changed_functions = 0usize;
            for function in &mut program.functions {
                if matches!(pass.run_on_function(function), PassChange::Changed) {
                    changed_functions += 1;
                }
                verify_function(function).map_err(|errors| {
                    PassManagerError::new(
                        format!("post-pass verification for {}", pass.name()),
                        errors,
                    )
                })?;
            }

            if matches!(pass.run_on_function(&mut program.top_level), PassChange::Changed) {
                changed_functions += 1;
            }
            verify_function(&program.top_level).map_err(|errors| {
                PassManagerError::new(
                    format!("post-pass verification for {}", pass.name()),
                    errors,
                )
            })?;

            reports.push(PassRunReport {
                pass_name: pass.name().into(),
                changed_functions,
            });
        }

        Ok(reports)
    }
}

pub fn default_pass_manager() -> MirPassManager {
    let mut manager = MirPassManager::new();
    manager.add_pass(ConstantFoldPass);
    manager.add_pass(DeadAssignmentEliminationPass);
    manager.add_pass(GotoChainCollapsePass);
    manager
}

pub fn optimize_program(program: &mut MirProgram) -> Result<Vec<PassRunReport>, PassManagerError> {
    let mut manager = default_pass_manager();
    manager.run_program(program)
}

pub fn pretty_print_program(program: &MirProgram) -> String {
    let mut out = String::new();

    for (index, function) in program.functions.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        pretty_print_function(&mut out, function, false, None);
    }

    if !program.functions.is_empty() {
        out.push('\n');
    }
    pretty_print_function(&mut out, &program.top_level, true, None);
    out
}

pub fn pretty_print_program_with_analysis(program: &MirProgram, analysis: &Analysis) -> String {
    let mut out = String::new();

    for (index, function) in program.functions.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        pretty_print_function(&mut out, function, false, Some(analysis));
    }

    if !program.functions.is_empty() {
        out.push('\n');
    }
    pretty_print_function(&mut out, &program.top_level, true, Some(analysis));
    out
}

#[derive(Default)]
pub struct GotoChainCollapsePass;

impl MirPass for GotoChainCollapsePass {
    fn name(&self) -> &'static str {
        "goto-chain-collapse"
    }

    fn run_on_function(&mut self, function: &mut MirFunction) -> PassChange {
        let mut changed = false;
        for block_index in 0..function.blocks.len() {
            let terminator = function.blocks[block_index].terminator.clone();
            let rewritten = match terminator {
                Terminator::Goto(target) => {
                    let collapsed = collapse_goto_target(function, target);
                    if collapsed != target {
                        changed = true;
                    }
                    Terminator::Goto(collapsed)
                }
                Terminator::Branch {
                    cond,
                    then_block,
                    else_block,
                } => {
                    let new_then = collapse_goto_target(function, then_block);
                    let new_else = collapse_goto_target(function, else_block);
                    if new_then != then_block || new_else != else_block {
                        changed = true;
                    }
                    Terminator::Branch {
                        cond,
                        then_block: new_then,
                        else_block: new_else,
                    }
                }
                other => other,
            };
            function.blocks[block_index].terminator = rewritten;
        }

        PassChange::from_bool(changed)
    }
}

#[derive(Default)]
pub struct ConstantFoldPass;

impl MirPass for ConstantFoldPass {
    fn name(&self) -> &'static str {
        "constant-fold"
    }

    fn run_on_function(&mut self, function: &mut MirFunction) -> PassChange {
        let mut changed = false;

        for block in &mut function.blocks {
            for statement in &mut block.statements {
                let Statement::Assign { value, .. } = statement;
                if let Some(folded) = fold_rvalue(value) {
                    *value = Rvalue::Use(folded);
                    changed = true;
                }
            }
        }

        PassChange::from_bool(changed)
    }
}

#[derive(Default)]
pub struct DeadAssignmentEliminationPass;

impl MirPass for DeadAssignmentEliminationPass {
    fn name(&self) -> &'static str {
        "dead-assignment-elimination"
    }

    fn run_on_function(&mut self, function: &mut MirFunction) -> PassChange {
        let mut changed = false;

        loop {
            let used = collect_used_locals(function);
            let mut iteration_changed = false;

            for block in &mut function.blocks {
                let before = block.statements.len();
                block.statements.retain(|stmt| match stmt {
                    Statement::Assign { target, value } => {
                        used.contains(target) || !is_pure_rvalue(value)
                    }
                });
                if block.statements.len() != before {
                    iteration_changed = true;
                }
            }

            if !iteration_changed {
                break;
            }
            changed = true;
        }

        PassChange::from_bool(changed)
    }
}

pub fn lower(program: &HirProgram) -> MirProgram {
    MirProgram {
        functions: program.functions.iter().map(lower_function).collect(),
        top_level: lower_top_level(&program.top_level),
    }
}

pub fn verify_program(program: &MirProgram) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();

    for (index, function) in program.functions.iter().enumerate() {
        if let Err(mut function_errors) = verify_function(function) {
            errors.push(VerifyError::new(format!("function[{index}] invalid")));
            errors.append(&mut function_errors);
        }
    }

    if let Err(mut function_errors) = verify_function(&program.top_level) {
        errors.push(VerifyError::new("top_level invalid"));
        errors.append(&mut function_errors);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub fn verify_function(function: &MirFunction) -> Result<(), Vec<VerifyError>> {
    let mut errors = Vec::new();

    if function.blocks.is_empty() {
        errors.push(VerifyError::new("function has no basic blocks"));
        return Err(errors);
    }

    if function.entry.0 as usize >= function.blocks.len() {
        errors.push(VerifyError::new(format!(
            "entry block {:?} does not exist",
            function.entry
        )));
    }

    let mut local_ids = HashSet::new();
    for (index, local) in function.locals.iter().enumerate() {
        if local.id.0 as usize != index {
            errors.push(VerifyError::new(format!(
                "local at index {index} has mismatched id {:?}",
                local.id
            )));
        }
        if !local_ids.insert(local.id) {
            errors.push(VerifyError::new(format!("duplicate local id {:?}", local.id)));
        }
    }

    for param in &function.params {
        if !local_ids.contains(param) {
            errors.push(VerifyError::new(format!(
                "parameter local {:?} is not declared",
                param
            )));
        }
    }

    let mut block_ids = HashSet::new();
    for (index, block) in function.blocks.iter().enumerate() {
        if block.id.0 as usize != index {
            errors.push(VerifyError::new(format!(
                "block at index {index} has mismatched id {:?}",
                block.id
            )));
        }
        if !block_ids.insert(block.id) {
            errors.push(VerifyError::new(format!("duplicate block id {:?}", block.id)));
        }

        for statement in &block.statements {
            verify_statement(statement, &local_ids, &mut errors);
        }
        verify_terminator(&block.terminator, &local_ids, &block_ids, function, &mut errors, block.id);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn verify_statement(
    statement: &Statement,
    local_ids: &HashSet<LocalId>,
    errors: &mut Vec<VerifyError>,
) {
    match statement {
        Statement::Assign { target, value } => {
            if !local_ids.contains(target) {
                errors.push(VerifyError::new(format!(
                    "assignment target {:?} is not declared",
                    target
                )));
            }
            verify_rvalue(value, local_ids, errors);
        }
    }
}

fn verify_rvalue(value: &Rvalue, local_ids: &HashSet<LocalId>, errors: &mut Vec<VerifyError>) {
    match value {
        Rvalue::Use(operand) => verify_operand(operand, local_ids, errors),
        Rvalue::Binary { left, right, .. } => {
            verify_operand(left, local_ids, errors);
            verify_operand(right, local_ids, errors);
        }
        Rvalue::Call { args, .. } => {
            for arg in args {
                verify_operand(arg, local_ids, errors);
            }
        }
    }
}

fn verify_operand(operand: &Operand, local_ids: &HashSet<LocalId>, errors: &mut Vec<VerifyError>) {
    if let Operand::Local(local) = operand {
        if !local_ids.contains(local) {
            errors.push(VerifyError::new(format!(
                "operand references undeclared local {:?}",
                local
            )));
        }
    }
}

fn verify_terminator(
    terminator: &Terminator,
    local_ids: &HashSet<LocalId>,
    _seen_block_ids: &HashSet<BlockId>,
    function: &MirFunction,
    errors: &mut Vec<VerifyError>,
    block_id: BlockId,
) {
    match terminator {
        Terminator::Goto(target) => verify_block_ref(*target, function, errors),
        Terminator::Branch {
            cond,
            then_block,
            else_block,
        } => {
            verify_operand(cond, local_ids, errors);
            verify_block_ref(*then_block, function, errors);
            verify_block_ref(*else_block, function, errors);
        }
        Terminator::Return(value) => {
            if let Some(operand) = value {
                verify_operand(operand, local_ids, errors);
            }
        }
        Terminator::Unreachable => {
            errors.push(VerifyError::new(format!(
                "block {:?} has incomplete terminator `Unreachable`",
                block_id
            )));
        }
    }
}

fn verify_block_ref(target: BlockId, function: &MirFunction, errors: &mut Vec<VerifyError>) {
    if target.0 as usize >= function.blocks.len() {
        errors.push(VerifyError::new(format!(
            "terminator references missing block {:?}",
            target
        )));
    }
}

fn collapse_goto_target(function: &MirFunction, start: BlockId) -> BlockId {
    let mut current = start;
    let mut seen = HashSet::new();

    loop {
        if !seen.insert(current) {
            return current;
        }

        let Some(block) = function.blocks.get(current.0 as usize) else {
            return current;
        };

        match &block.terminator {
            Terminator::Goto(next) if block.statements.is_empty() => current = *next,
            _ => return current,
        }
    }
}

fn prune_forwarding_blocks(function: &mut MirFunction) {
    loop {
        let predecessors = compute_predecessors(function);
        let mut changed = false;

        for block_index in 0..function.blocks.len() {
            let block_id = BlockId(block_index as u32);
            if block_id == function.entry {
                continue;
            }

            let block = &function.blocks[block_index];
            let Terminator::Goto(target) = block.terminator else {
                continue;
            };
            if !block.statements.is_empty() {
                continue;
            }

            let Some(preds) = predecessors.get(&block_id) else {
                continue;
            };
            if preds.len() != 1 {
                continue;
            }

            let pred = preds[0];
            redirect_successor(&mut function.blocks[pred.0 as usize].terminator, block_id, target);
            changed = true;
        }

        if !changed {
            break;
        }
    }

    compact_reachable_blocks(function);
}

fn compute_predecessors(function: &MirFunction) -> HashMap<BlockId, Vec<BlockId>> {
    let mut predecessors: HashMap<BlockId, Vec<BlockId>> = HashMap::new();
    for block in &function.blocks {
        match block.terminator {
            Terminator::Goto(target) => {
                predecessors.entry(target).or_default().push(block.id);
            }
            Terminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                predecessors.entry(then_block).or_default().push(block.id);
                predecessors.entry(else_block).or_default().push(block.id);
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }
    predecessors
}

fn redirect_successor(terminator: &mut Terminator, from: BlockId, to: BlockId) {
    match terminator {
        Terminator::Goto(target) => {
            if *target == from {
                *target = to;
            }
        }
        Terminator::Branch {
            then_block,
            else_block,
            ..
        } => {
            if *then_block == from {
                *then_block = to;
            }
            if *else_block == from {
                *else_block = to;
            }
        }
        Terminator::Return(_) | Terminator::Unreachable => {}
    }
}

fn compact_reachable_blocks(function: &mut MirFunction) {
    let reachable = collect_reachable_blocks(function);
    let mut kept = reachable.into_iter().collect::<Vec<_>>();
    kept.sort_by_key(|id| id.0);

    let mut remap = HashMap::new();
    for (new_index, old_id) in kept.iter().enumerate() {
        remap.insert(*old_id, BlockId(new_index as u32));
    }

    let mut new_blocks = Vec::with_capacity(kept.len());
    for old_id in kept {
        let mut block = function.blocks[old_id.0 as usize].clone();
        block.id = remap[&old_id];
        remap_terminator(&mut block.terminator, &remap);
        new_blocks.push(block);
    }

    function.entry = remap[&function.entry];
    function.blocks = new_blocks;
}

fn collect_reachable_blocks(function: &MirFunction) -> HashSet<BlockId> {
    let mut reachable = HashSet::new();
    let mut stack = vec![function.entry];

    while let Some(block_id) = stack.pop() {
        if !reachable.insert(block_id) {
            continue;
        }

        let block = &function.blocks[block_id.0 as usize];
        match block.terminator {
            Terminator::Goto(target) => stack.push(target),
            Terminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                stack.push(then_block);
                stack.push(else_block);
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }

    reachable
}

fn remap_terminator(terminator: &mut Terminator, remap: &HashMap<BlockId, BlockId>) {
    match terminator {
        Terminator::Goto(target) => {
            *target = remap[target];
        }
        Terminator::Branch {
            then_block,
            else_block,
            ..
        } => {
            *then_block = remap[then_block];
            *else_block = remap[else_block];
        }
        Terminator::Return(_) | Terminator::Unreachable => {}
    }
}

fn pretty_print_function(
    out: &mut String,
    function: &MirFunction,
    is_top_level: bool,
    analysis: Option<&Analysis>,
) {
    let temp_aliases = build_temp_aliases(function, analysis);
    let name = if is_top_level {
        "top_level".to_string()
    } else if let Some(symbol) = function.symbol {
        symbol_name(symbol, analysis, "fn")
    } else {
        "fn<?>".to_string()
    };
    let _ = writeln!(
        out,
        "{name} [return={}, fnty={}] {{",
        type_name(function.return_type, analysis),
        function
            .function_type
            .map(|ty| type_name(ty, analysis))
            .unwrap_or_else(|| "-".into())
    );

    if !function.params.is_empty() {
        let params = function
            .params
            .iter()
            .map(|param| format!("v{}", param.0))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "  params: {params}");
    }

    if !function.locals.is_empty() {
        let _ = writeln!(out, "  locals:");
        for local in &function.locals {
            let symbol = local
                .symbol
                .map(|symbol| symbol_name(symbol, analysis, "s"))
                .unwrap_or_else(|| "-".into());
            let _ = writeln!(
                out,
                "    v{}: {} [symbol={}]",
                local.id.0,
                type_name(local.ty, analysis),
                symbol
            );
        }
    }

    let predecessors = compute_predecessors(function);
    for block in &function.blocks {
        let pred_count = predecessors.get(&block.id).map_or(0, Vec::len);
        let entry_suffix = if block.id == function.entry { ", entry" } else { "" };
        let _ = writeln!(out, "  bb{} [preds={}{}]:", block.id.0, pred_count, entry_suffix);
        for statement in &block.statements {
            let _ = writeln!(
                out,
                "    {}",
                format_statement(statement, function, analysis, &temp_aliases)
            );
        }
        let _ = writeln!(
            out,
            "    {}",
            format_terminator(&block.terminator, function, analysis, &temp_aliases)
        );
    }

    let _ = writeln!(out, "}}");
}

fn format_statement(
    statement: &Statement,
    function: &MirFunction,
    analysis: Option<&Analysis>,
    temp_aliases: &HashMap<LocalId, String>,
) -> String {
    match statement {
        Statement::Assign { target, value } => {
            format!(
                "{} = {}",
                format_local(*target, function, analysis, temp_aliases),
                format_rvalue(value, function, analysis, temp_aliases)
            )
        }
    }
}

fn format_rvalue(
    value: &Rvalue,
    function: &MirFunction,
    analysis: Option<&Analysis>,
    temp_aliases: &HashMap<LocalId, String>,
) -> String {
    match value {
        Rvalue::Use(operand) => format_operand(operand, function, analysis, temp_aliases),
        Rvalue::Binary { op, left, right } => {
            format!(
                "{:?} {}, {}",
                op,
                format_operand(left, function, analysis, temp_aliases),
                format_operand(right, function, analysis, temp_aliases)
            )
        }
        Rvalue::Call { callee, args } => {
            let args = args
                .iter()
                .map(|operand| format_operand(operand, function, analysis, temp_aliases))
                .collect::<Vec<_>>()
                .join(", ");
            format!("call {}({args})", symbol_name(*callee, analysis, "s"))
        }
    }
}

fn symbol_name(symbol: SymbolId, analysis: Option<&Analysis>, fallback_prefix: &str) -> String {
    if let Some(analysis) = analysis {
        return analysis.symbol(symbol).name.clone();
    }
    format!("{fallback_prefix}#{}", symbol.index())
}

fn type_name(ty: TypeId, analysis: Option<&Analysis>) -> String {
    if let Some(analysis) = analysis {
        return analysis.type_name(ty);
    }
    format!("t{}", ty.index())
}

fn format_operand(
    operand: &Operand,
    function: &MirFunction,
    analysis: Option<&Analysis>,
    temp_aliases: &HashMap<LocalId, String>,
) -> String {
    match operand {
        Operand::Local(local) => format_local(*local, function, analysis, temp_aliases),
        Operand::Integer(value) => value.clone(),
        Operand::Bool(value) => value.to_string(),
    }
}

fn format_local(
    local: LocalId,
    function: &MirFunction,
    analysis: Option<&Analysis>,
    temp_aliases: &HashMap<LocalId, String>,
) -> String {
    let Some(decl) = function.locals.get(local.0 as usize) else {
        return format!("v{}", local.0);
    };
    if let (Some(symbol), Some(analysis)) = (decl.symbol, analysis) {
        return format!("{}[v{}]", analysis.symbol(symbol).name, local.0);
    }
    if let Some(alias) = temp_aliases.get(&local) {
        return format!("{alias}[v{}]", local.0);
    }
    format!("v{}", local.0)
}

fn format_terminator(
    terminator: &Terminator,
    function: &MirFunction,
    analysis: Option<&Analysis>,
    temp_aliases: &HashMap<LocalId, String>,
) -> String {
    match terminator {
        Terminator::Goto(target) => format!("goto bb{}", target.0),
        Terminator::Branch {
            cond,
            then_block,
            else_block,
        } => format!(
            "branch {} -> bb{}, bb{}",
            format_operand(cond, function, analysis, temp_aliases),
            then_block.0,
            else_block.0
        ),
        Terminator::Return(Some(value)) => {
            format!("return {}", format_operand(value, function, analysis, temp_aliases))
        }
        Terminator::Return(None) => "return".into(),
        Terminator::Unreachable => "unreachable".into(),
    }
}

fn build_temp_aliases(
    function: &MirFunction,
    analysis: Option<&Analysis>,
) -> HashMap<LocalId, String> {
    let mut aliases = HashMap::new();
    let mut assigned_counts: HashMap<LocalId, usize> = HashMap::new();
    let mut candidates: HashMap<LocalId, String> = HashMap::new();

    for block in &function.blocks {
        for statement in &block.statements {
            let Statement::Assign { target, value } = statement;
            *assigned_counts.entry(*target).or_insert(0) += 1;

            let Some(decl) = function.locals.get(target.0 as usize) else {
                continue;
            };
            if decl.symbol.is_some() {
                continue;
            }

            if let Some(alias) = derive_temp_alias(value, function, analysis) {
                candidates.insert(*target, alias);
            }
        }
    }

    for (local, count) in assigned_counts {
        if count == 1 {
            if let Some(alias) = candidates.remove(&local) {
                aliases.insert(local, alias);
            }
        }
    }

    aliases
}

fn derive_temp_alias(
    value: &Rvalue,
    function: &MirFunction,
    analysis: Option<&Analysis>,
) -> Option<String> {
    match value {
        Rvalue::Call { callee, .. } => {
            let base = symbol_name(*callee, analysis, "call");
            Some(format!("{base}_result"))
        }
        Rvalue::Use(Operand::Local(source)) => {
            let base = local_source_name(*source, function, analysis)?;
            Some(format!("{base}_copy"))
        }
        Rvalue::Use(Operand::Integer(_))
        | Rvalue::Use(Operand::Bool(_))
        | Rvalue::Binary { .. } => None,
    }
}

fn local_source_name(
    local: LocalId,
    function: &MirFunction,
    analysis: Option<&Analysis>,
) -> Option<String> {
    let decl = function.locals.get(local.0 as usize)?;
    let symbol = decl.symbol?;
    let analysis = analysis?;
    Some(analysis.symbol(symbol).name.clone())
}

fn fold_rvalue(value: &Rvalue) -> Option<Operand> {
    let Rvalue::Binary { op, left, right } = value else {
        return None;
    };

    match (left, right) {
        (Operand::Integer(left), Operand::Integer(right)) => {
            let left = left.parse::<i64>().ok()?;
            let right = right.parse::<i64>().ok()?;
            fold_int_binary(*op, left, right)
        }
        (Operand::Bool(left), Operand::Bool(right)) => fold_bool_binary(*op, *left, *right),
        _ => None,
    }
}

fn fold_int_binary(op: BinaryOp, left: i64, right: i64) -> Option<Operand> {
    match op {
        BinaryOp::Add => Some(Operand::Integer((left + right).to_string())),
        BinaryOp::Sub => Some(Operand::Integer((left - right).to_string())),
        BinaryOp::Mul => Some(Operand::Integer((left * right).to_string())),
        BinaryOp::Div => {
            if right == 0 {
                None
            } else {
                Some(Operand::Integer((left / right).to_string()))
            }
        }
        BinaryOp::Less => Some(Operand::Bool(left < right)),
        BinaryOp::LessEqual => Some(Operand::Bool(left <= right)),
        BinaryOp::Greater => Some(Operand::Bool(left > right)),
        BinaryOp::GreaterEqual => Some(Operand::Bool(left >= right)),
        BinaryOp::EqualEqual => Some(Operand::Bool(left == right)),
        BinaryOp::BangEqual => Some(Operand::Bool(left != right)),
        BinaryOp::AndAnd | BinaryOp::OrOr => None,
    }
}

fn fold_bool_binary(op: BinaryOp, left: bool, right: bool) -> Option<Operand> {
    match op {
        BinaryOp::EqualEqual => Some(Operand::Bool(left == right)),
        BinaryOp::BangEqual => Some(Operand::Bool(left != right)),
        BinaryOp::AndAnd => Some(Operand::Bool(left && right)),
        BinaryOp::OrOr => Some(Operand::Bool(left || right)),
        _ => None,
    }
}

fn collect_used_locals(function: &MirFunction) -> HashSet<LocalId> {
    let mut used = HashSet::new();
    for block in &function.blocks {
        for statement in &block.statements {
            match statement {
                Statement::Assign { value, .. } => collect_rvalue_locals(value, &mut used),
            }
        }
        collect_terminator_locals(&block.terminator, &mut used);
    }
    used
}

fn collect_rvalue_locals(value: &Rvalue, used: &mut HashSet<LocalId>) {
    match value {
        Rvalue::Use(operand) => collect_operand_local(operand, used),
        Rvalue::Binary { left, right, .. } => {
            collect_operand_local(left, used);
            collect_operand_local(right, used);
        }
        Rvalue::Call { args, .. } => {
            for arg in args {
                collect_operand_local(arg, used);
            }
        }
    }
}

fn collect_terminator_locals(terminator: &Terminator, used: &mut HashSet<LocalId>) {
    match terminator {
        Terminator::Branch { cond, .. } => collect_operand_local(cond, used),
        Terminator::Return(Some(operand)) => collect_operand_local(operand, used),
        Terminator::Goto(_) | Terminator::Return(None) | Terminator::Unreachable => {}
    }
}

fn collect_operand_local(operand: &Operand, used: &mut HashSet<LocalId>) {
    if let Operand::Local(local) = operand {
        used.insert(*local);
    }
}

fn is_pure_rvalue(value: &Rvalue) -> bool {
    matches!(value, Rvalue::Use(_) | Rvalue::Binary { .. })
}

fn lower_function(function: &HirFunction) -> MirFunction {
    let mut builder = FunctionBuilder::new(
        Some(function.symbol),
        Some(function.function_type),
        function.return_type,
    );
    let params = function
        .params
        .iter()
        .map(|param| builder.local_for_symbol(param.symbol, param.ty))
        .collect::<Vec<_>>();
    builder.params = params.clone();
    let ret = builder.lower_block_value(&function.body);
    builder.finish_with_return(ret)
}

fn lower_top_level(block: &HirBlock) -> MirFunction {
    let mut builder = FunctionBuilder::new(None, None, block.ty);
    let ret = builder.lower_block_value(block);
    builder.finish_with_return(ret)
}

struct FunctionBuilder {
    symbol: Option<SymbolId>,
    function_type: Option<TypeId>,
    return_type: TypeId,
    params: Vec<LocalId>,
    locals: Vec<LocalDecl>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    symbol_locals: HashMap<SymbolId, LocalId>,
}

impl FunctionBuilder {
    fn new(symbol: Option<SymbolId>, function_type: Option<TypeId>, return_type: TypeId) -> Self {
        let entry = BlockId(0);
        Self {
            symbol,
            function_type,
            return_type,
            params: Vec::new(),
            locals: Vec::new(),
            blocks: vec![BasicBlock {
                id: entry,
                statements: Vec::new(),
                terminator: Terminator::Unreachable,
            }],
            current: entry,
            symbol_locals: HashMap::new(),
        }
    }

    fn finish_with_return(mut self, ret: Option<Operand>) -> MirFunction {
        if !self.is_current_terminated() {
            self.set_terminator(Terminator::Return(ret));
        }
        let mut function = MirFunction {
            symbol: self.symbol,
            function_type: self.function_type,
            params: self.params,
            return_type: self.return_type,
            locals: self.locals,
            blocks: self.blocks,
            entry: BlockId(0),
        };
        prune_forwarding_blocks(&mut function);
        function
    }

    fn lower_block_value(&mut self, block: &HirBlock) -> Option<Operand> {
        let mut final_stmt_value = None;
        for (index, stmt) in block.statements.iter().enumerate() {
            let is_last = index + 1 == block.statements.len();
            let stmt_value = self.lower_stmt(stmt);
            if self.is_current_terminated() {
                return None;
            }
            if is_last && block.tail.is_none() {
                final_stmt_value = stmt_value;
            }
        }
        if self.is_current_terminated() {
            None
        } else {
            block
                .tail
                .as_deref()
                .and_then(|expr| self.lower_expr(expr))
                .or(final_stmt_value)
        }
    }

    fn lower_stmt(&mut self, stmt: &HirStmt) -> Option<Operand> {
        match stmt {
            HirStmt::Let(binding) => {
                let local = self.local_for_symbol(binding.symbol, binding.value.ty);
                let value = self
                    .lower_expr(&binding.value)
                    .expect("let initializer should lower to a value");
                self.push_stmt(Statement::Assign {
                    target: local,
                    value: Rvalue::Use(value),
                });
                None
            }
            HirStmt::Discard(expr) => {
                let _ = self.lower_expr(expr);
                None
            }
            HirStmt::Call(call) => {
                self.lower_call_stmt(call);
                None
            }
            HirStmt::If(branch) => self.lower_if_stmt(branch),
            HirStmt::Return(ret) => {
                let value = ret.value.as_ref().and_then(|expr| self.lower_expr(expr));
                self.set_terminator(Terminator::Return(value));
                None
            }
        }
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> Option<Operand> {
        match &expr.kind {
            HirExprKind::Integer(value) => Some(Operand::Integer(value.clone())),
            HirExprKind::Bool(value) => Some(Operand::Bool(*value)),
            HirExprKind::Symbol(symbol) => {
                Some(Operand::Local(*self.symbol_locals.get(symbol).expect("resolved local")))
            }
            HirExprKind::Block(block) => self.lower_block_value(block),
            HirExprKind::Binary { op, left, right } => {
                let left = self.lower_expr(left).expect("binary lhs");
                let right = self.lower_expr(right).expect("binary rhs");
                let temp = self.new_temp(expr.ty);
                self.push_stmt(Statement::Assign {
                    target: temp,
                    value: Rvalue::Binary {
                        op: *op,
                        left,
                        right,
                    },
                });
                Some(Operand::Local(temp))
            }
            HirExprKind::Call { callee, args } => {
                let args = args
                    .iter()
                    .map(|arg| self.lower_expr(arg).expect("call arg"))
                    .collect::<Vec<_>>();
                let temp = self.new_temp(expr.ty);
                self.push_stmt(Statement::Assign {
                    target: temp,
                    value: Rvalue::Call {
                        callee: *callee,
                        args,
                    },
                });
                Some(Operand::Local(temp))
            }
        }
    }

    fn lower_if_stmt(&mut self, branch: &HirIf) -> Option<Operand> {
        self.lower_if_expr(
            &branch.condition,
            &branch.then_branch,
            &branch.else_branch,
            branch.ty,
        )
    }

    fn lower_call_stmt(&mut self, call: &HirCall) {
        let args = call
            .args
            .iter()
            .map(|arg| self.lower_expr(arg).expect("call arg"))
            .collect::<Vec<_>>();
        let temp = self.new_temp(call.result_type);
        self.push_stmt(Statement::Assign {
            target: temp,
            value: Rvalue::Call {
                callee: call.callee,
                args,
            },
        });
    }

    fn lower_if_expr(
        &mut self,
        condition: &HirExpr,
        then_branch: &HirBlock,
        else_branch: &HirBlock,
        ty: TypeId,
    ) -> Option<Operand> {
        let cond = self.lower_expr(condition).expect("if condition");
        let then_block = self.new_block();
        let else_block = self.new_block();

        self.set_terminator(Terminator::Branch {
            cond,
            then_block,
            else_block,
        });

        self.switch_to(then_block);
        let then_value = self.lower_block_value(then_branch);
        let then_terminated = self.is_current_terminated();

        self.switch_to(else_block);
        let else_value = self.lower_block_value(else_branch);
        let else_terminated = self.is_current_terminated();

        if then_terminated && else_terminated {
            return None;
        }

        if then_terminated && !else_terminated {
            self.switch_to(else_block);
            return else_value;
        }

        if !then_terminated && else_terminated {
            self.switch_to(then_block);
            return then_value;
        }

        let merge_block = self.new_block();
        let result_local = if ty != TYPE_UNIT && ty != TYPE_NEVER {
            Some(self.new_temp(ty))
        } else {
            None
        };

        if !then_terminated {
            self.switch_to(then_block);
            if let (Some(result_local), Some(value)) = (result_local, then_value) {
                self.push_stmt(Statement::Assign {
                    target: result_local,
                    value: Rvalue::Use(value),
                });
            }
            self.switch_to(then_block);
            self.set_terminator(Terminator::Goto(merge_block));
        }
        if !else_terminated {
            self.switch_to(else_block);
            if let (Some(result_local), Some(value)) = (result_local, else_value) {
                self.push_stmt(Statement::Assign {
                    target: result_local,
                    value: Rvalue::Use(value),
                });
            }
            self.set_terminator(Terminator::Goto(merge_block));
        }

        self.switch_to(merge_block);
        result_local.map(Operand::Local)
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            id,
            statements: Vec::new(),
            terminator: Terminator::Unreachable,
        });
        id
    }

    fn switch_to(&mut self, block: BlockId) {
        self.current = block;
    }

    fn push_stmt(&mut self, stmt: Statement) {
        self.block_mut(self.current).statements.push(stmt);
    }

    fn set_terminator(&mut self, terminator: Terminator) {
        self.block_mut(self.current).terminator = terminator;
    }

    fn is_current_terminated(&self) -> bool {
        !matches!(
            self.blocks[self.current.0 as usize].terminator,
            Terminator::Unreachable
        )
    }

    fn new_temp(&mut self, ty: TypeId) -> LocalId {
        self.new_local(None, ty)
    }

    fn local_for_symbol(&mut self, symbol: SymbolId, ty: TypeId) -> LocalId {
        if let Some(local) = self.symbol_locals.get(&symbol).copied() {
            return local;
        }
        let local = self.new_local(Some(symbol), ty);
        self.symbol_locals.insert(symbol, local);
        local
    }

    fn new_local(&mut self, symbol: Option<SymbolId>, ty: TypeId) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(LocalDecl { id, symbol, ty });
        id
    }

    fn block_mut(&mut self, id: BlockId) -> &mut BasicBlock {
        &mut self.blocks[id.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BasicBlock, BlockId, ConstantFoldPass, DeadAssignmentEliminationPass,
        GotoChainCollapsePass, LocalDecl, LocalId, MirFunction, MirPassManager, MirProgram,
        Operand, Rvalue, Statement, Terminator, lower, optimize_program,
        pretty_print_program, pretty_print_program_with_analysis, verify_function,
    };
    use aster_ast::BinaryOp;
    use aster_hir::lower as lower_hir;
    use aster_parser::parse;
    use aster_sema::{TYPE_BOOL, TYPE_I32, TYPE_NEVER, TYPE_UNIT, analyze};

    #[test]
    fn lowers_if_to_branching_basic_blocks() {
        let parsed = parse("fn max(a: i32, b: i32) -> i32 { if a >= b { a } else { b } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let function = &mir.functions[0];
        assert!(function.blocks.len() >= 4);
        assert!(matches!(
            function.blocks[0].terminator,
            Terminator::Branch { .. }
        ));
        assert!(verify_function(function).is_ok());
    }

    #[test]
    fn lowers_calls_into_assignment_rvalues() {
        let parsed = parse("fn id(a: i32) -> i32 { a }\nfn main() -> i32 { id(4) }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let main_fn = &mir.functions[1];
        assert!(main_fn.blocks.iter().any(|block| {
            block.statements.iter().any(|stmt| {
                matches!(
                    stmt,
                    Statement::Assign {
                        value: Rvalue::Call { .. },
                        ..
                    }
                )
            })
        }));
        assert!(verify_function(main_fn).is_ok());
    }

    #[test]
    fn lowers_explicit_return_branches_without_never_temp() {
        let parsed =
            parse("fn score(a: i32, b: i32, prefer_left: bool) -> i32 { if prefer_left { return a; } else { return b; } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let function = &mir.functions[0];
        assert!(
            function
                .locals
                .iter()
                .all(|local| local.ty != TYPE_NEVER),
            "did not expect never-typed temps in MIR locals"
        );
        assert_eq!(function.blocks.len(), 3);
        assert!(matches!(function.blocks[1].terminator, Terminator::Return(Some(_))));
        assert!(matches!(function.blocks[2].terminator, Terminator::Return(Some(_))));
    }

    #[test]
    fn lowers_partially_diverging_if_without_merge_block() {
        let parsed =
            parse("fn choose(flag: bool) -> i32 { if flag { return 1; } else { 2 } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let function = &mir.functions[0];
        assert_eq!(function.blocks.len(), 3);
        assert!(matches!(function.blocks[0].terminator, Terminator::Branch { .. }));
        assert!(matches!(function.blocks[1].terminator, Terminator::Return(Some(_))));
        assert!(matches!(function.blocks[2].terminator, Terminator::Return(Some(_))));
        assert!(function
            .blocks
            .iter()
            .all(|block| !matches!(block.terminator, Terminator::Goto(_))));
    }

    #[test]
    fn prunes_single_predecessor_forwarding_blocks_after_nested_if_lowering() {
        let parsed = parse(
            "fn nested(a: bool, b: bool) -> i32 { if a { if b { 1 } else { 2 } } else { 3 } }",
        );
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let function = &mir.functions[0];
        let predecessors = super::compute_predecessors(function);

        for block in &function.blocks {
            if block.id == function.entry {
                continue;
            }
            let is_forwarder = block.statements.is_empty()
                && matches!(block.terminator, Terminator::Goto(_));
            let pred_count = predecessors.get(&block.id).map_or(0, Vec::len);
            assert!(
                !(is_forwarder && pred_count == 1),
                "unexpected single-predecessor forwarding block {:?}",
                block.id
            );
        }
        assert!(verify_function(function).is_ok());
    }

    #[test]
    fn pretty_printer_renders_block_labels_and_pred_counts() {
        let parsed = parse("fn choose(flag: bool) -> i32 { if flag { return 1; } else { 2 } }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let rendered = pretty_print_program(&mir);
        assert!(rendered.contains("fn#0"));
        assert!(rendered.contains("bb0 [preds=0, entry]:"));
        assert!(rendered.contains("branch v0"));
        assert!(rendered.contains("return 1"));
    }

    #[test]
    fn pretty_printer_uses_symbolic_temp_aliases_for_named_calls() {
        let parsed = parse("fn score(a: i32) -> i32 { a }\nlet result = score(1); result;");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mir = lower(&hir);
        let rendered = pretty_print_program_with_analysis(&mir, &analysis);
        assert!(rendered.contains("score_result[v1] = call score(1)"));
        assert!(rendered.contains("result[v0] = score_result[v1]"));
    }

    #[test]
    fn pretty_printer_uses_copy_aliases_for_direct_named_local_copies() {
        let parsed = parse("fn copy(a: i32) -> i32 { a }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let function_decl = match &parsed.program.items[0] {
            aster_ast::Item::Function(function) => function,
            _ => panic!("expected function item"),
        };
        let resolved = analysis
            .function_at(function_decl.span)
            .expect("resolved function metadata");
        let mir = MirProgram {
            functions: vec![MirFunction {
                symbol: Some(resolved.symbol),
                function_type: Some(resolved.function_type),
                params: vec![LocalId(0)],
                return_type: resolved.return_type,
                locals: vec![
                    LocalDecl {
                        id: LocalId(0),
                        symbol: Some(resolved.param_symbols[0]),
                        ty: TYPE_I32,
                    },
                    LocalDecl {
                        id: LocalId(1),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                ],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![Statement::Assign {
                        target: LocalId(1),
                        value: Rvalue::Use(Operand::Local(LocalId(0))),
                    }],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(1)))),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };
        let rendered = pretty_print_program_with_analysis(&mir, &analysis);
        assert!(rendered.contains("a_copy[v1] = a[v0]"));
        assert!(rendered.contains("return a_copy[v1]"));
    }

    #[test]
    fn verifier_rejects_missing_block_reference() {
        let function = MirFunction {
            symbol: None,
            function_type: None,
            params: vec![],
            return_type: TYPE_I32,
            locals: vec![],
            blocks: vec![BasicBlock {
                id: BlockId(0),
                statements: vec![],
                terminator: Terminator::Goto(BlockId(1)),
            }],
            entry: BlockId(0),
        };

        let errors = verify_function(&function).expect_err("expected verifier failure");
        assert!(errors.iter().any(|error| error.message.contains("missing block")));
    }

    #[test]
    fn verifier_rejects_undeclared_local_use() {
        let function = MirFunction {
            symbol: None,
            function_type: None,
            params: vec![],
            return_type: TYPE_I32,
            locals: vec![LocalDecl {
                id: LocalId(0),
                symbol: None,
                ty: TYPE_I32,
            }],
            blocks: vec![BasicBlock {
                id: BlockId(0),
                statements: vec![Statement::Assign {
                    target: LocalId(0),
                    value: Rvalue::Use(Operand::Local(LocalId(9))),
                }],
                terminator: Terminator::Return(Some(Operand::Local(LocalId(0)))),
            }],
            entry: BlockId(0),
        };

        let errors = verify_function(&function).expect_err("expected verifier failure");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("undeclared local")));
    }

    #[test]
    fn verifier_rejects_unreachable_placeholder_terminator() {
        let function = MirFunction {
            symbol: None,
            function_type: None,
            params: vec![],
            return_type: TYPE_BOOL,
            locals: vec![],
            blocks: vec![BasicBlock {
                id: BlockId(0),
                statements: vec![],
                terminator: Terminator::Unreachable,
            }],
            entry: BlockId(0),
        };

        let errors = verify_function(&function).expect_err("expected verifier failure");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("incomplete terminator")));
    }

    #[test]
    fn pass_manager_collapses_goto_chains() {
        let function = MirFunction {
            symbol: None,
            function_type: None,
            params: vec![],
            return_type: TYPE_I32,
            locals: vec![LocalDecl {
                id: LocalId(0),
                symbol: None,
                ty: TYPE_I32,
            }],
            blocks: vec![
                BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Goto(BlockId(1)),
                },
                BasicBlock {
                    id: BlockId(1),
                    statements: vec![],
                    terminator: Terminator::Goto(BlockId(2)),
                },
                BasicBlock {
                    id: BlockId(2),
                    statements: vec![],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(0)))),
                },
            ],
            entry: BlockId(0),
        };
        let mut program = super::MirProgram {
            functions: vec![function],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(GotoChainCollapsePass);
        let reports = manager.run_program(&mut program).expect("pass manager success");

        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].changed_functions, 1);
        assert_eq!(program.functions[0].blocks[0].terminator, Terminator::Goto(BlockId(2)));
    }

    #[test]
    fn pass_manager_rejects_invalid_input_before_running_passes() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_I32,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Goto(BlockId(9)),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(GotoChainCollapsePass);
        let error = manager
            .run_program(&mut program)
            .expect_err("expected pass manager failure");

        assert!(error.stage.contains("pre-pass verification"));
        assert!(error
            .verifier_errors
            .iter()
            .any(|err| err.message.contains("missing block")));
    }

    #[test]
    fn constant_fold_pass_rewrites_integer_binary_rvalues() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_I32,
                locals: vec![LocalDecl {
                    id: LocalId(0),
                    symbol: None,
                    ty: TYPE_I32,
                }],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![Statement::Assign {
                        target: LocalId(0),
                        value: Rvalue::Binary {
                            op: BinaryOp::Add,
                            left: Operand::Integer("2".into()),
                            right: Operand::Integer("3".into()),
                        },
                    }],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(0)))),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(ConstantFoldPass);
        let reports = manager.run_program(&mut program).expect("pass manager success");

        assert_eq!(reports[0].pass_name, "constant-fold");
        assert_eq!(reports[0].changed_functions, 1);
        let Statement::Assign { value, .. } = &program.functions[0].blocks[0].statements[0];
        assert_eq!(value, &Rvalue::Use(Operand::Integer("5".into())));
    }

    #[test]
    fn constant_fold_pass_rewrites_boolean_and_comparison_rvalues() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_BOOL,
                locals: vec![
                    LocalDecl {
                        id: LocalId(0),
                        symbol: None,
                        ty: TYPE_BOOL,
                    },
                    LocalDecl {
                        id: LocalId(1),
                        symbol: None,
                        ty: TYPE_BOOL,
                    },
                ],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![
                        Statement::Assign {
                            target: LocalId(0),
                            value: Rvalue::Binary {
                                op: BinaryOp::Less,
                                left: Operand::Integer("2".into()),
                                right: Operand::Integer("3".into()),
                            },
                        },
                        Statement::Assign {
                            target: LocalId(1),
                            value: Rvalue::Binary {
                                op: BinaryOp::AndAnd,
                                left: Operand::Bool(true),
                                right: Operand::Bool(false),
                            },
                        },
                    ],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(1)))),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(ConstantFoldPass);
        manager.run_program(&mut program).expect("pass manager success");

        let Statement::Assign { value, .. } = &program.functions[0].blocks[0].statements[0];
        assert_eq!(value, &Rvalue::Use(Operand::Bool(true)));
        let Statement::Assign { value, .. } = &program.functions[0].blocks[0].statements[1];
        assert_eq!(value, &Rvalue::Use(Operand::Bool(false)));
    }

    #[test]
    fn constant_fold_pass_skips_non_foldable_divide_by_zero() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_I32,
                locals: vec![LocalDecl {
                    id: LocalId(0),
                    symbol: None,
                    ty: TYPE_I32,
                }],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![Statement::Assign {
                        target: LocalId(0),
                        value: Rvalue::Binary {
                            op: BinaryOp::Div,
                            left: Operand::Integer("9".into()),
                            right: Operand::Integer("0".into()),
                        },
                    }],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(0)))),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(ConstantFoldPass);
        let reports = manager.run_program(&mut program).expect("pass manager success");

        assert_eq!(reports[0].changed_functions, 0);
        let Statement::Assign { value, .. } = &program.functions[0].blocks[0].statements[0];
        assert!(matches!(value, Rvalue::Binary { op: BinaryOp::Div, .. }));
    }

    #[test]
    fn dead_assignment_pass_removes_unused_pure_assignments_iteratively() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_I32,
                locals: vec![
                    LocalDecl {
                        id: LocalId(0),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                    LocalDecl {
                        id: LocalId(1),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                    LocalDecl {
                        id: LocalId(2),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                ],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![
                        Statement::Assign {
                            target: LocalId(0),
                            value: Rvalue::Use(Operand::Integer("1".into())),
                        },
                        Statement::Assign {
                            target: LocalId(1),
                            value: Rvalue::Binary {
                                op: BinaryOp::Add,
                                left: Operand::Local(LocalId(0)),
                                right: Operand::Integer("2".into()),
                            },
                        },
                        Statement::Assign {
                            target: LocalId(2),
                            value: Rvalue::Use(Operand::Integer("7".into())),
                        },
                    ],
                    terminator: Terminator::Return(Some(Operand::Local(LocalId(2)))),
                }],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let mut manager = MirPassManager::new();
        manager.add_pass(DeadAssignmentEliminationPass);
        let reports = manager.run_program(&mut program).expect("pass manager success");

        assert_eq!(reports[0].changed_functions, 1);
        let statements = &program.functions[0].blocks[0].statements;
        assert_eq!(statements.len(), 1);
        let Statement::Assign { target, .. } = &statements[0];
        assert_eq!(*target, LocalId(2));
    }

    #[test]
    fn dead_assignment_pass_keeps_calls_with_possible_side_effects() {
        let parsed = parse("fn side() -> i32 { 1 }\nfn main() -> i32 { side(); 0 }");
        let analysis = analyze(&parsed.program);
        assert!(analysis.diagnostics.is_empty(), "{:?}", analysis.diagnostics);
        let hir = lower_hir(&parsed.program, &analysis);
        let mut program = lower(&hir);

        let mut manager = MirPassManager::new();
        manager.add_pass(DeadAssignmentEliminationPass);
        let reports = manager.run_program(&mut program).expect("pass manager success");

        assert_eq!(reports[0].changed_functions, 0);
        let main_fn = &program.functions[1];
        assert!(main_fn.blocks[0].statements.iter().any(|stmt| {
            matches!(
                stmt,
                Statement::Assign {
                    value: Rvalue::Call { .. },
                    ..
                }
            )
        }));
    }

    #[test]
    fn default_pipeline_runs_registered_passes() {
        let mut program = super::MirProgram {
            functions: vec![MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_I32,
                locals: vec![
                    LocalDecl {
                        id: LocalId(0),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                    LocalDecl {
                        id: LocalId(1),
                        symbol: None,
                        ty: TYPE_I32,
                    },
                ],
                blocks: vec![
                    BasicBlock {
                        id: BlockId(0),
                        statements: vec![],
                        terminator: Terminator::Goto(BlockId(1)),
                    },
                    BasicBlock {
                        id: BlockId(1),
                        statements: vec![],
                        terminator: Terminator::Goto(BlockId(2)),
                    },
                    BasicBlock {
                        id: BlockId(2),
                        statements: vec![Statement::Assign {
                            target: LocalId(1),
                            value: Rvalue::Binary {
                                op: BinaryOp::Add,
                                left: Operand::Integer("2".into()),
                                right: Operand::Integer("3".into()),
                            },
                        }],
                        terminator: Terminator::Return(Some(Operand::Local(LocalId(1)))),
                    },
                ],
                entry: BlockId(0),
            }],
            top_level: MirFunction {
                symbol: None,
                function_type: None,
                params: vec![],
                return_type: TYPE_UNIT,
                locals: vec![],
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    statements: vec![],
                    terminator: Terminator::Return(None),
                }],
                entry: BlockId(0),
            },
        };

        let reports = optimize_program(&mut program).expect("default pipeline success");

        assert_eq!(reports.len(), 3);
        assert_eq!(reports[0].pass_name, "constant-fold");
        assert_eq!(reports[1].pass_name, "dead-assignment-elimination");
        assert_eq!(reports[2].pass_name, "goto-chain-collapse");
        let Statement::Assign { value, .. } = &program.functions[0].blocks[2].statements[0];
        assert_eq!(value, &Rvalue::Use(Operand::Integer("5".into())));
        assert_eq!(program.functions[0].blocks[0].terminator, Terminator::Goto(BlockId(2)));
    }
}
