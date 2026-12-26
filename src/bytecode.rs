use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::ast::*;
use crate::error::{MoroError, Span};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Const {
    I64(i64),
    #[serde(serialize_with = "ser_f64", deserialize_with = "de_f64")]
    F64(f64),
    Bool(bool),
    String(String),
    Unit,
}

fn ser_f64<S: serde::Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{:?}", v))
}

fn de_f64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let s = String::deserialize(d)?;
    s.parse::<f64>().map_err(|e| <D::Error as serde::de::Error>::custom(e.to_string()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Op {
    Const(u16),
    Pop,
    Dup,
    Load(u16),
    Store(u16),
    DefLocal(u16), // ensure slot exists; no-op at runtime except bounds
    Add, Sub, Mul, Div, Mod,
    Eq, NotEq, Lt, LtEq, Gt, GtEq,
    Neg, Not,
    Jump(usize),
    JumpIfFalse(usize),
    Call { name: String, argc: u8 },
    CallMethod { method: String, argc: u8 },
    CallBuiltin { name: String, argc: u8 },
    Ret,
    Print(u8),
    MakeArray(u16),
    IndexGet,
    IndexSet,
    ArrayPop(u16),
    TryUnwrap,
    MakeStruct { name: String, fields: Vec<String> },
    FieldGet(String),
    FieldSet(String),
    Len,
    MakeEnum { name: String, variant: String, argc: u8 },
    EnumField(u16),
    CheckEnum { name: String, variant: String },
    MakeClosure { func: String, argc: u8 },
    CallClosure { argc: u8 },
    Halt,
    CoerceTo(TypeName),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Chunk {
    pub ops: Vec<Op>,
    pub consts: Vec<Const>,
    /// (line, col) per op, parallel to `ops` (BC v5 error positions).
    #[serde(default)]
    pub spans: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BcFunction {
    pub name: String,
    pub params: Vec<String>,
    pub chunk: Chunk,
    pub local_count: usize,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BcProgram {
    pub functions: HashMap<String, BcFunction>,
}

struct Compiler<'a> {
    chunk: Chunk,
    locals: HashMap<String, u16>,
    scopes: Vec<Vec<(String, Option<u16>)>>,
    local_count: usize,
    loop_stack: Vec<LoopCtx>,
    struct_names: &'a std::collections::HashSet<String>,
    methods: &'a HashMap<String, std::collections::HashSet<String>>, // Type -> method names
    func_names: &'a std::collections::HashSet<String>,
    path: &'a str,
    _self_type: Option<String>,
    cur_line: u32,
    cur_col: u32,
    lambdas: Vec<BcFunction>,
    cur_ret_ty: Option<TypeName>,
}

struct LoopCtx {
    break_jumps: Vec<usize>,
    continue_jumps: Vec<usize>,
}

#[derive(Clone, Debug)]
enum LValueStep {
    Field(String),
    Index(u16, u32, u32),
}

impl<'a> Compiler<'a> {
    fn new(params: &[Param], struct_names: &'a std::collections::HashSet<String>, methods: &'a HashMap<String, std::collections::HashSet<String>>, func_names: &'a std::collections::HashSet<String>, path: &'a str, self_type: Option<String>) -> Self {
        let mut locals = HashMap::new();
        for p in params {
            let idx = locals.len() as u16;
            locals.insert(p.name.clone(), idx);
        }
        let local_count = locals.len();
        Self { chunk: Chunk::default(), locals, scopes: vec![Vec::new()], local_count, loop_stack: Vec::new(), struct_names, methods, func_names, path, _self_type: self_type, cur_line: 1, cur_col: 1, lambdas: Vec::new(), cur_ret_ty: None }
    }

    fn set_span(&mut self, line: usize, col: usize) {
        self.cur_line = line as u32;
        self.cur_col = col as u32;
    }

    fn emit(&mut self, op: Op) -> usize {
        let i = self.chunk.ops.len();
        self.chunk.ops.push(op);
        self.chunk.spans.push((self.cur_line, self.cur_col));
        i
    }

    fn add_const(&mut self, c: Const) -> u16 {
        let i = self.chunk.consts.len();
        self.chunk.consts.push(c);
        i as u16
    }

    fn alloc_local(&mut self, name: &str) -> u16 {
        let i = self.local_count as u16;
        self.local_count += 1;
        if let Some(scope) = self.scopes.last_mut()
            && !scope.iter().any(|(n, _)| n == name)
        {
            scope.push((name.to_string(), self.locals.get(name).copied()));
        }
        self.locals.insert(name.to_string(), i);
        i
    }

    fn push_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            for (name, prev) in scope.into_iter().rev() {
                match prev {
                    Some(slot) => { self.locals.insert(name, slot); }
                    None => { self.locals.remove(&name); }
                }
            }
        }
    }

    fn compile_block(&mut self, block: &Block) -> Result<(), MoroError> {
        self.push_scope();
        let mut result = Ok(());
        for s in &block.stmts {
            if let Err(e) = self.compile_stmt(s) { result = Err(e); break; }
        }
        self.pop_scope();
        result
    }

    fn compile_block_value(&mut self, block: &Block) -> Result<(), MoroError> {
        self.push_scope();
        let n = block.stmts.len();
        let mut result = Ok(());
        let mut value_done = false;
        for (i, s) in block.stmts.iter().enumerate() {
            if i + 1 == n
                && let Stmt::Expr(e) = s {
                    result = self.compile_expr(e);
                    value_done = true;
                    break;
                }
            if let Err(e) = self.compile_stmt(s) { result = Err(e); break; }
        }
        self.pop_scope();
        result?;
        if !value_done {
            let c = self.add_const(Const::Unit);
            self.emit(Op::Const(c));
        }
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), MoroError> {
        let (l, c) = stmt.line_col();
        self.set_span(l, c);
        match stmt {
            Stmt::Let { name, ty, value, .. } => {
                self.compile_expr(value)?;
                if let Some(t) = ty && has_f64_leaf(t) { let t = t.clone(); self.emit(Op::CoerceTo(t)); }
                let idx = self.alloc_local(name);
                self.emit(Op::Store(idx));
            }
            Stmt::Assign { name, value, line, col } => {
                self.compile_expr(value)?;
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *line, *col)))?;
                self.emit(Op::Store(idx));
            }
            Stmt::Expr(e) => { self.compile_expr(e)?; self.emit(Op::Pop); }
            Stmt::Return { value, .. } => {
                if let Some(v) = value { self.compile_expr(v)?; } else { let c = self.add_const(Const::Unit); self.emit(Op::Const(c)); }
                if let Some(t) = self.cur_ret_ty.clone() && has_f64_leaf(&t) { self.emit(Op::CoerceTo(t)); }
                self.emit(Op::Ret);
            }
            Stmt::If { cond, then_block, else_block, .. } => {
                self.compile_expr(cond)?;
                let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                self.compile_block(then_block)?;
                if let Some(eb) = else_block {
                    let jend = self.emit(Op::Jump(usize::MAX));
                    let else_pos = self.chunk.ops.len();
                    self.patch(jf, else_pos);
                    self.compile_block(eb)?;
                    let end = self.chunk.ops.len();
                    self.patch(jend, end);
                } else {
                    let end = self.chunk.ops.len();
                    self.patch(jf, end);
                }
            }
            Stmt::While { cond, body, .. } => {
                let start = self.chunk.ops.len();
                self.compile_expr(cond)?;
                let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                self.loop_stack.push(LoopCtx { break_jumps: Vec::new(), continue_jumps: Vec::new() });
                self.compile_block(body)?;
                self.emit(Op::Jump(start));
                let end = self.chunk.ops.len();
                let ctx = self.loop_stack.pop().ok_or_else(|| MoroError::runtime("internal: loop stack underflow"))?;
                self.patch(jf, end);
                for b in ctx.break_jumps { self.patch(b, end); }
                for c in ctx.continue_jumps { self.patch(c, start); }
            }
            Stmt::For { name, iter, body, .. } => {
                self.compile_expr(iter)?;
                let arr_tmp = self.alloc_local(&format!("__for_arr_{}", self.local_count));
                self.emit(Op::Store(arr_tmp));
                let idx_tmp = self.alloc_local(&format!("__for_idx_{}", self.local_count));
                let zero = self.add_const(Const::I64(0));
                self.emit(Op::Const(zero));
                self.emit(Op::Store(idx_tmp));
                let start = self.chunk.ops.len();
                self.emit(Op::Load(idx_tmp));
                self.emit(Op::Load(arr_tmp));
                self.emit(Op::Len);
                self.emit(Op::Lt);
                let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                self.emit(Op::Load(arr_tmp));
                self.emit(Op::Load(idx_tmp));
                self.emit(Op::IndexGet);
                self.push_scope();
                let var_idx = self.alloc_local(name);
                self.emit(Op::Store(var_idx));
                self.loop_stack.push(LoopCtx { break_jumps: Vec::new(), continue_jumps: Vec::new() });
                self.compile_block(body)?;
                let continue_target = self.chunk.ops.len();
                self.emit(Op::Load(idx_tmp));
                let one = self.add_const(Const::I64(1));
                self.emit(Op::Const(one));
                self.emit(Op::Add);
                self.emit(Op::Store(idx_tmp));
                self.emit(Op::Jump(start));
                let end = self.chunk.ops.len();
                let ctx = self.loop_stack.pop().ok_or_else(|| MoroError::runtime("internal: loop stack underflow"))?;
                self.patch(jf, end);
                for b in ctx.break_jumps { self.patch(b, end); }
                for c in ctx.continue_jumps { self.patch(c, continue_target); }
                self.pop_scope();
            }
            Stmt::ForRange { name, start, end, inclusive, body, .. } => {
                self.push_scope();
                self.compile_expr(start)?;
                let i_tmp = self.alloc_local(name);
                self.emit(Op::Store(i_tmp));
                self.compile_expr(end)?;
                let end_tmp = self.alloc_local(&format!("__range_end_{}", self.local_count));
                self.emit(Op::Store(end_tmp));
                let loop_start = self.chunk.ops.len();
                self.emit(Op::Load(i_tmp));
                self.emit(Op::Load(end_tmp));
                self.emit(if *inclusive { Op::LtEq } else { Op::Lt });
                let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                self.loop_stack.push(LoopCtx { break_jumps: Vec::new(), continue_jumps: Vec::new() });
                self.compile_block(body)?;
                let continue_target = self.chunk.ops.len();
                if *inclusive {
                    self.emit(Op::Load(i_tmp));
                    self.emit(Op::Load(end_tmp));
                    self.emit(Op::NotEq);
                    let do_inc = self.emit(Op::JumpIfFalse(usize::MAX));
                    self.emit(Op::Load(i_tmp));
                    let one = self.add_const(Const::I64(1));
                    self.emit(Op::Const(one));
                    self.emit(Op::Add);
                    self.emit(Op::Store(i_tmp));
                    self.emit(Op::Jump(loop_start));
                    let loop_end = self.chunk.ops.len();
                    self.patch(do_inc, loop_end);
                    let ctx = self.loop_stack.pop().ok_or_else(|| MoroError::runtime("internal: loop stack underflow"))?;
                    self.patch(jf, loop_end);
                    for b in ctx.break_jumps { self.patch(b, loop_end); }
                    for c in ctx.continue_jumps { self.patch(c, continue_target); }
                } else {
                    self.emit(Op::Load(i_tmp));
                    let one = self.add_const(Const::I64(1));
                    self.emit(Op::Const(one));
                    self.emit(Op::Add);
                    self.emit(Op::Store(i_tmp));
                    self.emit(Op::Jump(loop_start));
                    let loop_end = self.chunk.ops.len();
                    let ctx = self.loop_stack.pop().ok_or_else(|| MoroError::runtime("internal: loop stack underflow"))?;
                    self.patch(jf, loop_end);
                    for b in ctx.break_jumps { self.patch(b, loop_end); }
                    for c in ctx.continue_jumps { self.patch(c, continue_target); }
                }
                self.pop_scope();
            }
            Stmt::Break { .. } => {
                let j = self.emit(Op::Jump(usize::MAX));
                if let Some(ctx) = self.loop_stack.last_mut() { ctx.break_jumps.push(j); }
            }
            Stmt::Continue { .. } => {
                let j = self.emit(Op::Jump(usize::MAX));
                if let Some(ctx) = self.loop_stack.last_mut() { ctx.continue_jumps.push(j); }
            }
            Stmt::Block { block, .. } => { self.compile_block(block)?; }
            Stmt::IndexAssign { target, index, value, line, col } => {
                self.compile_lvalue_index_set(target, index, value, *line, *col)?;
            }
            Stmt::FieldAssign { target, field, value, line, col } => {
                self.compile_lvalue_field_set(target, field, value, *line, *col)?;
            }
            Stmt::Match { expr, arms, .. } => {
                self.compile_expr(expr)?;
                let tmp = self.alloc_local(&format!("__match_{}", self.local_count));
                self.emit(Op::Store(tmp));
                let mut end_jumps = Vec::new();
                for arm in arms {
                    let jf = self.compile_pattern_test(tmp, &arm.pattern)?;
                    self.push_scope();
                    // bind
                    self.compile_pattern_bind(tmp, &arm.pattern);
                    let gjf = if let Some(guard) = &arm.guard {
                        self.compile_expr(guard)?;
                        Some(self.emit(Op::JumpIfFalse(usize::MAX)))
                    } else { None };
                    self.compile_block(&arm.body)?;
                    self.unbind_pattern(&arm.pattern);
                    self.pop_scope();
                    end_jumps.push(self.emit(Op::Jump(usize::MAX)));
                    let next = self.chunk.ops.len();
                    self.patch(jf, next);
                    if let Some(g) = gjf { self.patch(g, next); }
                }
                let end = self.chunk.ops.len();
                for j in end_jumps { self.patch(j, end); }
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    fn compile_lvalue_descend(&mut self, base: &Expr, line: usize, col: usize) -> Result<(u16, Vec<LValueStep>), MoroError> {
        let mut steps = Vec::new();
        self.compile_lvalue_descend_rec(base, &mut steps, line, col)?;
        let root = self.lvalue_root_local_base(base, line, col)?;
        Ok((root, steps))
    }

    fn lvalue_root_local_base(&self, base: &Expr, line: usize, col: usize) -> Result<u16, MoroError> {
        match base {
            Expr::Ident(name, _, _) => self.locals.get(name).copied().ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, line, col))),
            Expr::SelfVal(_, _) => self.locals.get("self").copied().ok_or_else(|| MoroError::runtime_at("self used outside method".to_string(), Span::new(self.path, line, col))),
            Expr::Field { target, .. } | Expr::Index { target, .. } => self.lvalue_root_local_base(target, line, col),
            _ => Err(MoroError::runtime_at("assignment target root must be a variable".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn compile_lvalue_descend_rec(&mut self, base: &Expr, steps: &mut Vec<LValueStep>, line: usize, col: usize) -> Result<(), MoroError> {
        match base {
            Expr::Ident(_, _, _) | Expr::SelfVal(_, _) => Ok(()),
            Expr::Field { target, field, .. } => {
                self.compile_lvalue_descend_rec(target, steps, line, col)?;
                steps.push(LValueStep::Field(field.clone()));
                Ok(())
            }
            Expr::Index { target, index, line: il, col: ic } => {
                self.compile_lvalue_descend_rec(target, steps, line, col)?;
                self.compile_expr(index)?;
                let tmp = self.alloc_local(&format!("__lv_idx_{}", self.local_count));
                self.emit(Op::Store(tmp));
                steps.push(LValueStep::Index(tmp, *il as u32, *ic as u32));
                Ok(())
            }
            _ => Err(MoroError::runtime_at("assignment target must be a mutable variable, field, or index path".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn emit_lvalue_load(&mut self, base: &Expr, line: usize, col: usize) -> Result<(u16, Vec<LValueStep>), MoroError> {
        let root = self.lvalue_root_local_base(base, line, col)?;
        let mut steps = Vec::new();
        self.compile_lvalue_descend_rec(base, &mut steps, line, col)?;
        self.emit(Op::Load(root));
        for step in &steps {
            match step {
                LValueStep::Field(f) => { self.emit(Op::Dup); self.emit(Op::FieldGet(f.clone())); }
                LValueStep::Index(tmp, l, c) => { self.emit(Op::Dup); self.emit(Op::Load(*tmp)); self.set_span(*l as usize, *c as usize); self.emit(Op::IndexGet); }
            }
        }
        Ok((root, steps))
    }

    fn emit_lvalue_writeback(&mut self, root: u16, steps: &[LValueStep]) {
        for step in steps.iter().rev() {
            match step {
                LValueStep::Field(f) => { self.emit(Op::FieldSet(f.clone())); }
                LValueStep::Index(tmp, l, c) => {
                    let tmp_v = self.alloc_local(&format!("__lv_v_{}", self.local_count));
                    self.emit(Op::Store(tmp_v));
                    self.emit(Op::Load(*tmp));
                    self.emit(Op::Load(tmp_v));
                    self.set_span(*l as usize, *c as usize);
                    self.emit(Op::IndexSet);
                }
            }
        }
        self.emit(Op::Store(root));
    }

    fn compile_lvalue_field_set(&mut self, base: &Expr, field: &str, value: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        let (root, steps) = self.emit_lvalue_load(base, line, col)?;
        self.compile_expr(value)?;
        self.emit(Op::FieldSet(field.to_string()));
        self.emit_lvalue_writeback(root, &steps);
        Ok(())
    }

    fn compile_lvalue_index_set(&mut self, base: &Expr, index: &Expr, value: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        let (root, steps) = self.emit_lvalue_load(base, line, col)?;
        self.compile_expr(index)?;
        self.compile_expr(value)?;
        self.set_span(line, col);
        self.emit(Op::IndexSet);
        self.emit_lvalue_writeback(root, &steps);
        Ok(())
    }

    fn compile_lvalue_field_push(&mut self, base: &Expr, field: &str, val: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        let (root, steps) = self.emit_lvalue_load(base, line, col)?;
        self.emit(Op::Dup);
        self.emit(Op::FieldGet(field.to_string()));
        self.compile_expr(val)?;
        self.emit(Op::CallBuiltin { name: "push".into(), argc: 2 });
        self.emit(Op::FieldSet(field.to_string()));
        self.emit_lvalue_writeback(root, &steps);
        let c = self.add_const(Const::Unit);
        self.emit(Op::Const(c));
        Ok(())
    }

    fn compile_lvalue_field_pop(&mut self, base: &Expr, field: &str, line: usize, col: usize) -> Result<(), MoroError> {
        let (root, steps) = self.emit_lvalue_load(base, line, col)?;
        let tmp_arr = self.alloc_local(&format!("__pop_arr_{}", self.local_count));
        let tmp_popped = self.alloc_local(&format!("__pop_val_{}", self.local_count));
        self.emit(Op::Dup);
        self.emit(Op::FieldGet(field.to_string()));
        self.emit(Op::Store(tmp_arr));
        self.emit(Op::ArrayPop(tmp_arr));
        self.emit(Op::Store(tmp_popped));
        self.emit(Op::Load(tmp_arr));
        self.emit(Op::FieldSet(field.to_string()));
        self.emit_lvalue_writeback(root, &steps);
        self.emit(Op::Load(tmp_popped));
        Ok(())
    }

    fn compile_lvalue_push(&mut self, place: &Expr, val: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        match place {
            Expr::Ident(name, l2, c2) => {
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *l2, *c2)))?;
                self.emit(Op::Load(idx));
                self.compile_expr(val)?;
                self.emit(Op::CallBuiltin { name: "push".into(), argc: 2 });
                self.emit(Op::Store(idx));
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            Expr::Field { target, field, .. } => self.compile_lvalue_field_push(target, field, val, line, col),
            Expr::Index { .. } | Expr::SelfVal(_, _) => {
                let (root, steps) = self.emit_lvalue_load(place, line, col)?;
                self.compile_expr(val)?;
                self.emit(Op::CallBuiltin { name: "push".into(), argc: 2 });
                self.emit_lvalue_writeback(root, &steps);
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            _ => Err(MoroError::runtime_at("push() first argument must be a mutable array variable, field, or index path".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn compile_lvalue_sort(&mut self, place: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        match place {
            Expr::Ident(name, l2, c2) => {
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *l2, *c2)))?;
                self.emit(Op::Load(idx));
                self.emit(Op::CallBuiltin { name: "sort".into(), argc: 1 });
                self.emit(Op::Store(idx));
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            Expr::Field { target, field, .. } => {
                let (root, steps) = self.emit_lvalue_load(target, line, col)?;
                self.emit(Op::Dup);
                self.emit(Op::FieldGet(field.to_string()));
                self.emit(Op::CallBuiltin { name: "sort".into(), argc: 1 });
                self.emit(Op::FieldSet(field.to_string()));
                self.emit_lvalue_writeback(root, &steps);
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            Expr::Index { .. } | Expr::SelfVal(_, _) => {
                let (root, steps) = self.emit_lvalue_load(place, line, col)?;
                self.emit(Op::CallBuiltin { name: "sort".into(), argc: 1 });
                self.emit_lvalue_writeback(root, &steps);
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            _ => Err(MoroError::runtime_at("sort() first argument must be a mutable array variable, field, or index path".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn compile_lvalue_reverse(&mut self, place: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        match place {
            Expr::Ident(name, l2, c2) => {
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *l2, *c2)))?;
                self.emit(Op::Load(idx));
                self.emit(Op::CallBuiltin { name: "reverse".into(), argc: 1 });
                self.emit(Op::Store(idx));
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            Expr::Field { target, field, .. } => {
                let (root, steps) = self.emit_lvalue_load(target, line, col)?;
                self.emit(Op::Dup);
                self.emit(Op::FieldGet(field.to_string()));
                self.emit(Op::CallBuiltin { name: "reverse".into(), argc: 1 });
                self.emit(Op::FieldSet(field.to_string()));
                self.emit_lvalue_writeback(root, &steps);
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            Expr::Index { .. } | Expr::SelfVal(_, _) => {
                let (root, steps) = self.emit_lvalue_load(place, line, col)?;
                self.emit(Op::CallBuiltin { name: "reverse".into(), argc: 1 });
                self.emit_lvalue_writeback(root, &steps);
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                Ok(())
            }
            _ => Err(MoroError::runtime_at("reverse() first argument must be a mutable array variable, field, or index path".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn compile_lvalue_pop(&mut self, place: &Expr, line: usize, col: usize) -> Result<(), MoroError> {
        match place {
            Expr::Ident(name, l2, c2) => {
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *l2, *c2)))?;
                self.emit(Op::ArrayPop(idx));
                Ok(())
            }
            Expr::Field { target, field, .. } => self.compile_lvalue_field_pop(target, field, line, col),
            Expr::Index { .. } | Expr::SelfVal(_, _) => {
                let (root, steps) = self.emit_lvalue_load(place, line, col)?;
                let tmp_arr = self.alloc_local(&format!("__pop_arr_{}", self.local_count));
                let tmp_popped = self.alloc_local(&format!("__pop_val_{}", self.local_count));
                self.emit(Op::Store(tmp_arr));
                self.emit(Op::ArrayPop(tmp_arr));
                self.emit(Op::Store(tmp_popped));
                self.emit(Op::Load(tmp_arr));
                self.emit_lvalue_writeback(root, &steps);
                self.emit(Op::Load(tmp_popped));
                Ok(())
            }
            _ => Err(MoroError::runtime_at("pop() first argument must be a mutable array variable, field, or index path".to_string(), Span::new(self.path, line, col))),
        }
    }

    fn patch(&mut self, idx: usize, target: usize) {
        match &mut self.chunk.ops[idx] {
            Op::Jump(t) | Op::JumpIfFalse(t) => *t = target,
            _ => {}
        }
    }

    fn compile_pattern_test(&mut self, tmp: u16, pat: &Pattern) -> Result<usize, MoroError> {
        self.compile_pattern_value_test(tmp, pat)?;
        Ok(self.emit(Op::JumpIfFalse(usize::MAX)))
    }

    // Emits code leaving exactly one bool on the stack: true iff `pat` matches the value in `tmp`.
    fn compile_pattern_value_test(&mut self, tmp: u16, pat: &Pattern) -> Result<(), MoroError> {
        match pat {
            Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _) => {
                let c = self.add_const(Const::Bool(true));
                self.emit(Op::Const(c));
            }
            Pattern::None(_, _) => {
                self.emit(Op::Load(tmp));
                self.emit(Op::CallBuiltin { name: "is_none".into(), argc: 1 });
            }
            Pattern::Some(_, _, _) => {
                self.emit(Op::Load(tmp));
                self.emit(Op::CallBuiltin { name: "is_some".into(), argc: 1 });
            }
            Pattern::Ok(_, _, _) => {
                self.emit(Op::Load(tmp));
                self.emit(Op::CallBuiltin { name: "is_ok".into(), argc: 1 });
            }
            Pattern::Err(_, _, _) => {
                self.emit(Op::Load(tmp));
                self.emit(Op::CallBuiltin { name: "is_err".into(), argc: 1 });
            }
            Pattern::Int(v, _, _) => {
                self.emit(Op::Load(tmp));
                let c = self.add_const(Const::I64(*v));
                self.emit(Op::Const(c));
                self.emit(Op::Eq);
            }
            Pattern::Str(s, _, _) => {
                self.emit(Op::Load(tmp));
                let c = self.add_const(Const::String(s.clone()));
                self.emit(Op::Const(c));
                self.emit(Op::Eq);
            }
            Pattern::Bool(b, _, _) => {
                self.emit(Op::Load(tmp));
                let c = self.add_const(Const::Bool(*b));
                self.emit(Op::Const(c));
                self.emit(Op::Eq);
            }
            Pattern::Enum { enum_name, variant, fields, .. } => {
                self.emit(Op::Load(tmp));
                self.emit(Op::CheckEnum { name: enum_name.clone(), variant: variant.clone() });
                let mut jf2s = Vec::new();
                for (i, sub) in fields.iter().enumerate() {
                    if matches!(sub, Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _)) { continue; }
                    self.emit(Op::Dup);
                    jf2s.push(self.emit(Op::JumpIfFalse(usize::MAX)));
                    self.emit(Op::Pop);
                    let ftmp = self.alloc_local(&format!("__pat_field_{}", self.local_count));
                    self.emit(Op::Load(tmp));
                    self.emit(Op::EnumField(i as u16));
                    self.emit(Op::Store(ftmp));
                    self.compile_pattern_value_test(ftmp, sub)?;
                }
                let end = self.chunk.ops.len();
                for j in jf2s { self.patch(j, end); }
            }
            Pattern::Struct { name, fields, .. } => {
                self.emit(Op::Load(tmp));
                let ci = self.add_const(Const::String(name.clone()));
                self.emit(Op::Const(ci));
                self.emit(Op::CallBuiltin { name: "__is_struct".into(), argc: 2 });
                let mut jf2s = Vec::new();
                for (fname, sub) in fields {
                    if matches!(sub, Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _)) { continue; }
                    self.emit(Op::Dup);
                    jf2s.push(self.emit(Op::JumpIfFalse(usize::MAX)));
                    self.emit(Op::Pop);
                    let ftmp = self.alloc_local(&format!("__pat_field_{}", self.local_count));
                    self.emit(Op::Load(tmp));
                    self.emit(Op::FieldGet(fname.clone()));
                    self.emit(Op::Store(ftmp));
                    self.compile_pattern_value_test(ftmp, sub)?;
                }
                let end = self.chunk.ops.len();
                for j in jf2s { self.patch(j, end); }
            }
        }
        Ok(())
    }

    fn compile_pattern_bind(&mut self, tmp: u16, pat: &Pattern) {
        match pat {
            Pattern::Bind(name, _, _) => {
                self.emit(Op::Load(tmp));
                let idx = self.alloc_local(name);
                self.emit(Op::Store(idx));
            }
            Pattern::Some(n, _, _) | Pattern::Ok(n, _, _) | Pattern::Err(n, _, _) => {
                let unwrap = match pat {
                    Pattern::Some(_, _, _) => "__unwrap_some",
                    Pattern::Ok(_, _, _) => "__unwrap_ok",
                    _ => "__unwrap_err",
                };
                self.emit(Op::Load(tmp));
                self.emit(Op::CallBuiltin { name: unwrap.into(), argc: 1 });
                let idx = self.alloc_local(n);
                self.emit(Op::Store(idx));
            }
            Pattern::Enum { fields, .. } => {
                for (i, sub) in fields.iter().enumerate() {
                    if matches!(sub, Pattern::Wildcard(_, _)) { continue; }
                    let ftmp = self.alloc_local(&format!("__pat_field_{}", self.local_count));
                    self.emit(Op::Load(tmp));
                    self.emit(Op::EnumField(i as u16));
                    self.emit(Op::Store(ftmp));
                    self.compile_pattern_bind(ftmp, sub);
                }
            }
            Pattern::Struct { fields, .. } => {
                for (fname, sub) in fields {
                    if matches!(sub, Pattern::Wildcard(_, _)) { continue; }
                    let ftmp = self.alloc_local(&format!("__pat_field_{}", self.local_count));
                    self.emit(Op::Load(tmp));
                    self.emit(Op::FieldGet(fname.clone()));
                    self.emit(Op::Store(ftmp));
                    self.compile_pattern_bind(ftmp, sub);
                }
            }
            _ => {}
        }
    }

    fn unbind_pattern(&mut self, pat: &Pattern) {
        fn collect(pat: &Pattern, out: &mut Vec<String>) {
            match pat {
                Pattern::Bind(n, _, _) | Pattern::Some(n, _, _) | Pattern::Ok(n, _, _) | Pattern::Err(n, _, _) => out.push(n.clone()),
                Pattern::Enum { fields, .. } => for f in fields { collect(f, out); },
                Pattern::Struct { fields, .. } => for (_, f) in fields { collect(f, out); },
                _ => {}
            }
        }
        let mut names = Vec::new();
        collect(pat, &mut names);
        for n in names { self.locals.remove(&n); }
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_lambda(&mut self, lname: &str, cap_names: &[String], params: &[Param], body: &[Stmt], line: usize, col: usize, ret_ty: &Option<TypeName>) -> Result<(), MoroError> {
        let mut locals: HashMap<String, u16> = HashMap::new();
        for n in cap_names {
            let idx = locals.len() as u16;
            locals.insert(n.clone(), idx);
        }
        for prm in params {
            let idx = locals.len() as u16;
            locals.insert(prm.name.clone(), idx);
        }
        let local_count = locals.len();
        let mut sub = Compiler {
            chunk: Chunk::default(),
            locals,
            scopes: vec![Vec::new()],
            local_count,
            loop_stack: Vec::new(),
            struct_names: self.struct_names,
            methods: self.methods,
            func_names: self.func_names,
            path: self.path,
            _self_type: self._self_type.clone(),
            cur_line: line as u32,
            cur_col: col as u32,
            lambdas: Vec::new(),
            cur_ret_ty: ret_ty.clone(),
        };
        for prm in params {
            if has_f64_leaf(&prm.ty) {
                let idx = sub.locals[&prm.name];
                sub.emit(Op::Load(idx));
                sub.emit(Op::CoerceTo(prm.ty.clone()));
                sub.emit(Op::Store(idx));
            }
        }
        for stmt in body { sub.compile_stmt(stmt)?; }
        let ci = sub.add_const(Const::Unit);
        sub.emit(Op::Const(ci));
        sub.emit(Op::Ret);
        let chunk = sub.chunk;
        let lc = sub.local_count;
        let nested = std::mem::take(&mut sub.lambdas);
        self.lambdas.extend(nested);
        let mut all_params: Vec<String> = cap_names.to_vec();
        for prm in params { all_params.push(prm.name.clone()); }
        self.lambdas.push(BcFunction { name: lname.to_string(), params: all_params, chunk, local_count: lc, path: self.path.to_string() });
        Ok(())
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<(), MoroError> {
        let (l, c) = expr.line_col();
        self.set_span(l, c);
        match expr {
            Expr::Int(v, _, _) => { let c = self.add_const(Const::I64(*v)); self.emit(Op::Const(c)); }
            Expr::Float(v, _, _) => { let c = self.add_const(Const::F64(*v)); self.emit(Op::Const(c)); }
            Expr::Bool(v, _, _) => { let c = self.add_const(Const::Bool(*v)); self.emit(Op::Const(c)); }
            Expr::String(v, _, _) => { let c = self.add_const(Const::String(v.clone())); self.emit(Op::Const(c)); }
            Expr::InterpolatedString(parts, _, _) => {
                let mut first = true;
                for p in parts {
                    match p {
                        InterpPart::Lit(s) => {
                            let c = self.add_const(Const::String(s.clone()));
                            self.emit(Op::Const(c));
                        }
                        InterpPart::Expr(e) => {
                            self.compile_expr(e)?;
                            self.emit(Op::CallBuiltin { name: "__to_string".into(), argc: 1 });
                        }
                    }
                    if !first { self.emit(Op::Add); } else { first = false; }
                }
                if first {
                    let c = self.add_const(Const::String(String::new()));
                    self.emit(Op::Const(c));
                }
            },
            Expr::Ident(name, line, col) => {
                if let Some(&idx) = self.locals.get(name) {
                    self.emit(Op::Load(idx));
                } else if self.func_names.contains(name.as_str()) {
                    self.emit(Op::MakeClosure { func: name.clone(), argc: 0 });
                } else {
                    return Err(MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new(self.path, *line, *col)));
                }
            }
            Expr::Group(inner) => self.compile_expr(inner)?,
            Expr::Array { elements, .. } => {
                for e in elements { self.compile_expr(e)?; }
                self.emit(Op::MakeArray(elements.len() as u16));
            }
            Expr::Index { target, index, line, col } => {
                self.compile_expr(target)?;
                self.compile_expr(index)?;
                self.set_span(*line, *col);
                self.emit(Op::IndexGet);
            }
            Expr::Unary { op, expr, line, col } => {
                self.compile_expr(expr)?;
                self.set_span(*line, *col);
                match op { UnaryOp::Neg => self.emit(Op::Neg), UnaryOp::Not => self.emit(Op::Not) };
            }
            Expr::Binary { op, left, right, line, col } => {
                match op {
                    BinaryOp::And => {
                        self.compile_expr(left)?;
                        self.emit(Op::Dup);
                        let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                        self.emit(Op::Pop);
                        self.compile_expr(right)?;
                        let end = self.chunk.ops.len();
                        self.patch(jf, end);
                    }
                    BinaryOp::Or => {
                        self.compile_expr(left)?;
                        self.emit(Op::Dup);
                        let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                        let jend = self.emit(Op::Jump(usize::MAX));
                        let rhs = self.chunk.ops.len();
                        self.patch(jf, rhs);
                        self.emit(Op::Pop);
                        self.compile_expr(right)?;
                        let end = self.chunk.ops.len();
                        self.patch(jend, end);
                    }
                    _ => {
                        self.compile_expr(left)?;
                        self.compile_expr(right)?;
                        let o = match op {
                            BinaryOp::Add => Op::Add, BinaryOp::Sub => Op::Sub, BinaryOp::Mul => Op::Mul, BinaryOp::Div => Op::Div, BinaryOp::Mod => Op::Mod,
                            BinaryOp::Eq => Op::Eq, BinaryOp::NotEq => Op::NotEq, BinaryOp::Lt => Op::Lt, BinaryOp::LtEq => Op::LtEq,
                            BinaryOp::Gt => Op::Gt, BinaryOp::GtEq => Op::GtEq,
                            BinaryOp::And | BinaryOp::Or => unreachable!(),
                        };
                        self.set_span(*line, *col);
                        self.emit(o);
                    }
                }
            }
            Expr::SelfVal(line, col) => {
                let idx = *self.locals.get("self").ok_or_else(|| MoroError::runtime_at("self used outside method".to_string(), Span::new(self.path, *line, *col)))?;
                self.emit(Op::Load(idx));
            }
            Expr::EnumConstruct { enum_name, variant, fields, line, col, .. } => {
                for e in fields { self.compile_expr(e)?; }
                self.set_span(*line, *col);
                self.emit(Op::MakeEnum { name: enum_name.clone(), variant: variant.clone(), argc: fields.len() as u8 });
            }
            Expr::StructLit { name, fields, module, line, col, .. } => {
                for (_, e) in fields { self.compile_expr(e)?; }
                let fnames = fields.iter().map(|(n,_)| n.clone()).collect::<Vec<_>>();
                let sname = if let Some(m) = module { format!("{}::{}", m, name) } else { name.clone() };
                self.set_span(*line, *col);
                self.emit(Op::MakeStruct { name: sname, fields: fnames });
            }
            Expr::Field { target, field, line, col } => {
                self.compile_expr(target)?;
                self.set_span(*line, *col);
                self.emit(Op::FieldGet(field.clone()));
            }
            Expr::MethodCall { target, method, args, line, col } => {
                // Static/type method: Type.method(...)
                if let Expr::Ident(tname, _, _) = target.as_ref() {
                    if self.struct_names.contains(tname) && self.methods.get(tname).map(|m| m.contains(method)).unwrap_or(false) {
                        for a in args { self.compile_expr(a)?; }
                        self.set_span(*line, *col);
                        self.emit(Op::Call { name: mangle_method(tname, method), argc: args.len() as u8 });
                        return Ok(());
                    }
                    // Module alias function call: math.add(...) parsed as MethodCall
                    if !self.locals.contains_key(tname) {
                        for a in args { self.compile_expr(a)?; }
                        self.set_span(*line, *col);
                        self.emit(Op::Call { name: format!("{}::{}", tname, method), argc: args.len() as u8 });
                        return Ok(());
                    }
                }
                // Dot push/pop on arrays: place-based mutation (like prefix push/pop).
                if method == "push" && args.len() == 1 && matches!(target.as_ref(), Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. }) {
                    self.compile_lvalue_push(target, &args[0], *line, *col)?;
                    return Ok(());
                }
                if method == "pop" && args.is_empty() && matches!(target.as_ref(), Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. }) {
                    self.compile_lvalue_pop(target, *line, *col)?;
                    return Ok(());
                }
                if method == "reverse" && args.is_empty() && matches!(target.as_ref(), Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. }) {
                    self.compile_lvalue_reverse(target, *line, *col)?;
                    return Ok(());
                }
                // Instance method: push target, then args; CallMethod pops args+target
                self.compile_expr(target)?;
                for a in args { self.compile_expr(a)?; }
                self.set_span(*line, *col);
                self.emit(Op::CallMethod { method: method.clone(), argc: args.len() as u8 });
            }
            Expr::Lambda { params, ret_ty, body, line, col } => {
                let mut caps: Vec<(String, u16)> = self.locals.iter().map(|(n, i)| (n.clone(), *i)).collect();
                caps.sort_by_key(|(_, i)| *i);
                let cap_names: Vec<String> = caps.iter().map(|(n, _)| n.clone()).collect();
                let lname = format!("__lambda_{}_{}", line, col);
                self.compile_lambda(&lname, &cap_names, params, body, *line, *col, ret_ty)?;
                for (_, idx) in &caps { self.emit(Op::Load(*idx)); }
                self.set_span(*line, *col);
                self.emit(Op::MakeClosure { func: lname, argc: caps.len() as u8 });
            }
            Expr::Invoke { callee, args, line, col } => {
                self.compile_expr(callee)?;
                for a in args { self.compile_expr(a)?; }
                self.set_span(*line, *col);
                self.emit(Op::CallClosure { argc: args.len() as u8 });
            }
            Expr::Call { module: Some(m), callee, args, line, col } => {
                for a in args { self.compile_expr(a)?; }
                self.set_span(*line, *col);
                self.emit(Op::Call { name: format!("{}::{}", m, callee), argc: args.len() as u8 });
            }
            Expr::Call { module: None, callee, args, line, col, .. } => {
                // User-defined functions shadow builtins with the same name.
                if let Some(&idx) = self.locals.get(callee.as_str()) {
                    self.emit(Op::Load(idx));
                    for a in args { self.compile_expr(a)?; }
                    self.set_span(*line, *col);
                    self.emit(Op::CallClosure { argc: args.len() as u8 });
                    return Ok(());
                }
                if self.func_names.contains(callee.as_str()) {
                    for a in args { self.compile_expr(a)?; }
                    self.set_span(*line, *col);
                    self.emit(Op::Call { name: callee.clone(), argc: args.len() as u8 });
                    return Ok(());
                }
                match callee.as_str() {
                    "print" => {
                        for a in args { self.compile_expr(a)?; }
                        self.set_span(*line, *col);
                        self.emit(Op::Print(args.len() as u8));
                        let c = self.add_const(Const::Unit);
                        self.emit(Op::Const(c));
                    }
                    "len" | "clone" | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "ok_or" | "unwrap" | "expect" | "Some" | "None" | "Ok" | "Err" | "read_file" | "write_file" | "file_exists" | "args" | "env_get" | "read_line" | "exit" | "panic" | "assert" | "abs" | "min" | "max" | "clamp" | "sign" | "pow" | "to_string" | "contains" | "starts_with" | "ends_with" | "trim" | "replace" | "split" | "join" | "char_at" | "substring" | "index_of" | "parse_int" | "parse_float" | "is_empty" | "map_keys" | "map_values" | "map_new" | "map_insert" | "map_get" | "map_contains" | "map_remove" | "sqrt" | "to_upper" | "to_lower" | "repeat" => {
                        for a in args { self.compile_expr(a)?; }
                        self.set_span(*line, *col);
                        self.emit(Op::CallBuiltin { name: callee.clone(), argc: args.len() as u8 });
                    }
                    "push" => {
                        if args.len() != 2 { return Err(MoroError::runtime_at("push() expects 2 arguments".to_string(), Span::new(self.path, *line, *col))); }
                        self.compile_lvalue_push(&args[0], &args[1], *line, *col)?;
                    }
                    "pop" => {
                        if args.len() != 1 { return Err(MoroError::runtime_at("pop() expects 1 argument".to_string(), Span::new(self.path, *line, *col))); }
                        self.compile_lvalue_pop(&args[0], *line, *col)?;
                    }
                    "sort" => {
                        if args.len() != 1 { return Err(MoroError::runtime_at("sort() expects 1 argument".to_string(), Span::new(self.path, *line, *col))); }
                        self.compile_lvalue_sort(&args[0], *line, *col)?;
                    }
                    "reverse" => {
                        if args.len() != 1 { return Err(MoroError::runtime_at("reverse() expects 1 argument".to_string(), Span::new(self.path, *line, *col))); }
                        self.compile_lvalue_reverse(&args[0], *line, *col)?;
                    }
                    _ => {
                        for a in args { self.compile_expr(a)?; }
                        self.set_span(*line, *col);
                        self.emit(Op::Call { name: callee.clone(), argc: args.len() as u8 });
                    }
                }
            }
            Expr::Try { expr, line, col } => {
                self.compile_expr(expr)?;
                self.set_span(*line, *col);
                self.emit(Op::TryUnwrap);
            }
            Expr::IfExpr { cond, then_block, else_block, .. } => {
                self.compile_expr(cond)?;
                let jf = self.emit(Op::JumpIfFalse(usize::MAX));
                self.compile_block_value(then_block)?;
                let jend = self.emit(Op::Jump(usize::MAX));
                let else_pos = self.chunk.ops.len();
                self.patch(jf, else_pos);
                self.compile_block_value(else_block)?;
                let end = self.chunk.ops.len();
                self.patch(jend, end);
            }
            Expr::Block { block, .. } => {
                self.compile_block_value(block)?;
            }
            Expr::Match { expr, arms, .. } => {
                self.compile_expr(expr)?;
                let tmp = self.alloc_local(&format!("__match_{}", self.local_count));
                self.emit(Op::Store(tmp));
                let mut end_jumps = Vec::new();
                for arm in arms {
                    let jf = self.compile_pattern_test(tmp, &arm.pattern)?;
                    self.push_scope();
                    self.compile_pattern_bind(tmp, &arm.pattern);
                    let gjf = if let Some(guard) = &arm.guard {
                        self.compile_expr(guard)?;
                        Some(self.emit(Op::JumpIfFalse(usize::MAX)))
                    } else { None };
                    self.compile_expr(&arm.body)?;
                    self.unbind_pattern(&arm.pattern);
                    self.pop_scope();
                    end_jumps.push(self.emit(Op::Jump(usize::MAX)));
                    let next = self.chunk.ops.len();
                    self.patch(jf, next);
                    if let Some(g) = gjf { self.patch(g, next); }
                }
                // should be exhaustive; push unit as fallback
                let c = self.add_const(Const::Unit);
                self.emit(Op::Const(c));
                let end = self.chunk.ops.len();
                for j in end_jumps { self.patch(j, end); }
            }
        }
        Ok(())
    }
}

fn mangle_method(type_name: &str, method: &str) -> String {
    format!("{}__{}", type_name, method)
}

fn module_alias(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("mod")
        .replace(|c: char| !c.is_alphanumeric() && c != '_', "_")
}

fn aliases_for(mpath: &str, program: &Program, modules: &HashMap<String, Program>, root_path: &str) -> Vec<String> {
    let mut aliases = Vec::new();
    let stem = module_alias(mpath);
    aliases.push(stem.clone());
    let mcanon = std::path::Path::new(mpath).canonicalize().ok();
    let mut scan = |base: &std::path::Path, imports: &[crate::ast::ImportDecl]| {
        for imp in imports {
            if let Some(a) = &imp.alias {
                let p = if std::path::Path::new(&imp.path).is_absolute() {
                    std::path::PathBuf::from(&imp.path)
                } else {
                    base.join(&imp.path)
                };
                let pcan = p.canonicalize().ok();
                if pcan.is_some() && pcan == mcanon && !aliases.iter().any(|x| x == a) {
                    aliases.push(a.clone());
                }
            }
        }
    };
    let root_base = std::path::Path::new(root_path).parent().unwrap_or(std::path::Path::new("."));
    scan(root_base, &program.imports);
    for (p2, prog2) in modules {
        let base = std::path::Path::new(p2).parent().unwrap_or(std::path::Path::new("."));
        scan(base, &prog2.imports);
    }
    aliases
}

fn unique_module_primary(mpath: &str, modules: &HashMap<String, Program>) -> String {
    let stem = module_alias(mpath);
    let canon = |p: &str| std::path::Path::new(p).canonicalize().map(|c| c.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string());
    let mc = canon(mpath);
    let mut same: Vec<String> = modules.keys().filter(|k| module_alias(k) == stem).cloned().collect();
    if !same.iter().any(|k| canon(k) != mc) { return stem; }
    same.sort_by_key(|k| canon(k));
    let idx = same.iter().position(|k| canon(k) == mc).unwrap_or(0);
    if idx == 0 { stem } else { format!("{}__m{}", stem, idx + 1) }
}

pub struct BcCompiler<'a> {
    out: BcProgram,
    struct_names: std::collections::HashSet<String>,
    methods: HashMap<String, std::collections::HashSet<String>>,
    fn_aliases: HashMap<String, String>,
    method_aliases: HashMap<(String, String), String>,
    main_func_names: std::collections::HashSet<String>,
    main_skeleton: &'a Program,
    modules_skeleton: &'a HashMap<String, Program>,
    root_path: String,
    module_func_names: HashMap<String, std::collections::HashSet<String>>,
    module_alias_cache: HashMap<String, (Vec<String>, String)>,
}

impl<'a> BcCompiler<'a> {
    pub fn new(main_skeleton: &'a Program, modules_skeleton: &'a HashMap<String, Program>, path: &str) -> Self {
        let mut c = Self {
            out: BcProgram::default(),
            struct_names: std::collections::HashSet::new(),
            methods: HashMap::new(),
            fn_aliases: HashMap::new(),
            method_aliases: HashMap::new(),
            main_func_names: main_skeleton.functions.iter().map(|f| f.name.clone()).collect(),
            main_skeleton,
            modules_skeleton,
            root_path: path.to_string(),
            module_func_names: HashMap::new(),
            module_alias_cache: HashMap::new(),
        };
        c.register_structs(main_skeleton);
        for mprog in modules_skeleton.values() { c.register_structs(mprog); }
        for (mpath, mprog) in modules_skeleton {
            c.module_func_names.insert(mpath.clone(), mprog.functions.iter().map(|f| f.name.clone()).collect());
        }
        c
    }

    fn register_structs(&mut self, prog: &Program) {
        for s in &prog.structs {
            self.struct_names.insert(s.name.clone());
            let entry = self.methods.entry(s.name.clone()).or_default();
            for m in &s.methods { entry.insert(m.name.clone()); }
        }
        for imp in &prog.impls {
            self.struct_names.insert(imp.name.clone());
            let entry = self.methods.entry(imp.name.clone()).or_default();
            for m in &imp.methods { entry.insert(m.name.clone()); }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_one(&mut self, name: String, params: &[Param], body: &Block, ret_ty: &Option<TypeName>, self_type: Option<String>, func_names: &std::collections::HashSet<String>, path: &str) -> Result<BcFunction, MoroError> {
        let mut c = Compiler::new(params, &self.struct_names, &self.methods, func_names, path, self_type);
        c.cur_ret_ty = ret_ty.clone();
        for p in params {
            if has_f64_leaf(&p.ty) {
                let idx = c.locals[&p.name];
                c.emit(Op::Load(idx));
                c.emit(Op::CoerceTo(p.ty.clone()));
                c.emit(Op::Store(idx));
            }
        }
        c.compile_block(body)?;
        for lf in std::mem::take(&mut c.lambdas) { self.out.functions.insert(lf.name.clone(), lf); }
        let cidx = c.add_const(Const::Unit);
        c.emit(Op::Const(cidx));
        c.emit(Op::Ret);
        Ok(BcFunction { name: name.clone(), params: params.iter().map(|p| p.name.clone()).collect(), chunk: c.chunk, local_count: c.local_count, path: path.to_string() })
    }

    pub fn main_fn(&mut self, f: &Function) -> Result<(), MoroError> {
        let bf = self.compile_one(f.name.clone(), &f.params, &f.body, &f.return_type, None, &self.main_func_names.clone(), &self.root_path.clone())?;
        self.out.functions.insert(bf.name.clone(), bf);
        Ok(())
    }

    pub fn main_method(&mut self, f: &Function, self_type: &str) -> Result<(), MoroError> {
        let name = mangle_method(self_type, &f.name);
        let bf = self.compile_one(name.clone(), &f.params, &f.body, &f.return_type, Some(self_type.to_string()), &self.main_func_names.clone(), &self.root_path.clone())?;
        self.out.functions.insert(name, bf);
        Ok(())
    }

    fn module_aliases(&mut self, mpath: &str) -> (Vec<String>, String) {
        if let Some(v) = self.module_alias_cache.get(mpath) { return v.clone(); }
        let aliases = aliases_for(mpath, self.main_skeleton, self.modules_skeleton, &self.root_path);
        let primary = if self.modules_skeleton.contains_key(mpath) {
            unique_module_primary(mpath, self.modules_skeleton)
        } else {
            aliases.first().cloned().unwrap_or_else(|| module_alias(mpath))
        };
        self.module_alias_cache.insert(mpath.to_string(), (aliases.clone(), primary.clone()));
        (aliases, primary)
    }

    pub fn module_fn(&mut self, mpath: &str, f: &Function) -> Result<(), MoroError> {
        let func_names = self.module_func_names.get(mpath).cloned().unwrap_or_default();
        let (aliases, primary) = self.module_aliases(mpath);
        let cname = format!("{}__fn__{}", primary, f.name);
        let bf = self.compile_one(cname.clone(), &f.params, &f.body, &f.return_type, None, &func_names, mpath)?;
        self.out.functions.insert(cname.clone(), bf);
        for a in &aliases { self.fn_aliases.insert(format!("{}::{}", a, f.name), cname.clone()); }
        Ok(())
    }

    pub fn module_method(&mut self, mpath: &str, f: &Function, self_type: &str) -> Result<(), MoroError> {
        let func_names = self.module_func_names.get(mpath).cloned().unwrap_or_default();
        let (aliases, primary) = self.module_aliases(mpath);
        let cname = format!("{}__{}__{}", primary, self_type, f.name);
        let bf = self.compile_one(cname.clone(), &f.params, &f.body, &f.return_type, Some(self_type.to_string()), &func_names, mpath)?;
        self.out.functions.insert(cname.clone(), bf.clone());
        let plain = mangle_method(self_type, &f.name);
        self.out.functions.entry(plain).or_insert(bf.clone());
        for a in &aliases {
            self.method_aliases.insert((format!("{}::{}", a, self_type), f.name.clone()), cname.clone());
            let alias_mangled = mangle_method(&format!("{}::{}", a, self_type), &f.name);
            self.out.functions.insert(alias_mangled, bf.clone());
        }
        Ok(())
    }

    pub fn finish(mut self) -> BcProgram {
        // Per-caller alias maps: two different modules may import different
        // files under the same alias (e.g. both `as lib`); the global
        // fn_aliases map would resolve both to whichever registered last.
        // Build, for each importing unit (main + every module), a map from
        // "alias::fn" (and module-stem::fn) to the target module's canonical
        // mangled name, resolved relative to the importing unit.
        let mut caller_maps: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut importers: Vec<(String, Vec<crate::ast::ImportDecl>)> =
            vec![(self.root_path.clone(), self.main_skeleton.imports.clone())];
        for (p, prog) in self.modules_skeleton.iter() {
            importers.push((p.clone(), prog.imports.clone()));
        }
        for (imp_path, imports) in &importers {
            let base = std::path::Path::new(imp_path).parent().unwrap_or(std::path::Path::new("."));
            let mut map: HashMap<String, String> = HashMap::new();
            for imp in imports {
                let resolved = if std::path::Path::new(&imp.path).is_absolute() {
                    std::path::PathBuf::from(&imp.path)
                } else {
                    base.join(&imp.path)
                };
                let resolved_str = resolved.to_string_lossy().to_string();
                let target = if self.modules_skeleton.contains_key(&resolved_str) {
                    Some(resolved_str.clone())
                } else {
                    let rcanon = resolved.canonicalize().ok();
                    self.modules_skeleton.keys().find(|k| {
                        rcanon.is_some() && std::path::Path::new(k).canonicalize().ok() == rcanon
                    }).cloned()
                };
                if let Some(target) = target {
                    let (_, primary) = self.module_aliases(&target);
                    let mut alias_list: Vec<String> = Vec::new();
                    if let Some(a) = &imp.alias { alias_list.push(a.clone()); }
                    let stem = module_alias(&target);
                    if !alias_list.iter().any(|x| x == &stem) { alias_list.push(stem); }
                    if let Some(names) = self.module_func_names.get(&target).cloned() {
                        for n in &names {
                            let cname = format!("{}__fn__{}", primary, n);
                            for a in &alias_list {
                                map.insert(format!("{}::{}", a, n), cname.clone());
                            }
                        }
                    }
                    if let Some(tprog) = self.modules_skeleton.get(&target) {
                        let mut tys: Vec<(String, Vec<String>)> = Vec::new();
                        for s in &tprog.structs {
                            tys.push((s.name.clone(), s.methods.iter().map(|m| m.name.clone()).collect()));
                        }
                        for im in &tprog.impls {
                            tys.push((im.name.clone(), im.methods.iter().map(|m| m.name.clone()).collect()));
                        }
                        for (ty, meths) in &tys {
                            for m in meths {
                                let cname = format!("{}__{}__{}", primary, ty, m);
                                for a in &alias_list {
                                    map.insert(mangle_method(&format!("{}::{}", a, ty), m), cname.clone());
                                }
                            }
                        }
                    }
                }
            }
            caller_maps.insert(imp_path.clone(), map);
        }
        let mut plain_maps: HashMap<String, HashMap<String, String>> = HashMap::new();
        for mpath in self.module_func_names.keys().cloned().collect::<Vec<_>>() {
            if mpath == self.root_path { continue; }
            let (_, primary) = self.module_aliases(&mpath);
            let mut m: HashMap<String, String> = HashMap::new();
            if let Some(names) = self.module_func_names.get(&mpath) {
                for n in names { m.insert(n.clone(), format!("{}__fn__{}", primary, n)); }
            }
            plain_maps.insert(mpath, m);
        }
        let empty_methods: HashMap<(String, String), String> = HashMap::new();
        for bf in self.out.functions.values_mut() {
            if let Some(cm) = caller_maps.get(&bf.path) {
                rewrite_calls(&mut bf.chunk, cm, &empty_methods);
            }
            rewrite_calls(&mut bf.chunk, &self.fn_aliases, &self.method_aliases);
            if let Some(pm) = plain_maps.get(&bf.path) {
                for op in &mut bf.chunk.ops {
                    if let Op::Call { name, .. } = op
                        && let Some(target) = pm.get(name) { *name = target.clone(); }
                    if let Op::MakeClosure { func, .. } = op
                        && let Some(target) = pm.get(func.as_str()) { *func = target.clone(); }
                }
            }
        }
        self.out
    }
}

pub fn compile_program(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<BcProgram, MoroError> {
    let mut c = BcCompiler::new(program, modules, path);
    for f in &program.functions { c.main_fn(f)?; }
    for s in &program.structs {
        for m in &s.methods { c.main_method(m, &s.name)?; }
    }
    for imp in &program.impls {
        for m in &imp.methods { c.main_method(m, &imp.name)?; }
    }
    let mut mod_paths: Vec<String> = modules.keys().cloned().collect();
    mod_paths.sort();
    for mpath in &mod_paths {
        let mprog = match modules.get(mpath) { Some(p) => p, None => continue };
        for f in &mprog.functions { c.module_fn(mpath, f)?; }
        for s in &mprog.structs {
            for m in &s.methods { c.module_method(mpath, m, &s.name)?; }
        }
        for im in &mprog.impls {
            for m in &im.methods { c.module_method(mpath, m, &im.name)?; }
        }
    }
    Ok(c.finish())
}

fn rewrite_calls(chunk: &mut Chunk, fn_aliases: &HashMap<String, String>, _method_aliases: &HashMap<(String, String), String>) {
    for op in &mut chunk.ops {
        if let Op::Call { name, .. } = op
            && let Some(target) = fn_aliases.get(name) { *name = target.clone(); }
        if let Op::MakeClosure { func, .. } = op
            && let Some(target) = fn_aliases.get(func.as_str()) { *func = target.clone(); }
    }
    // method aliases for module-qualified static method calls are resolved at compile time as Call with rewritten name;
    // CallMethod is for runtime dispatch by struct name, so module-qualified type methods are emitted as Call.
}

#[derive(Debug, Clone)]
pub enum Val {
    I64(i64),
    F64(f64),
    Bool(bool),
    String(String),
    Array(Vec<Val>),
    Map(Rc<RefCell<Vec<(Val, Val)>>>),
    Struct { name: String, fields: Vec<(String, Val)> },
    Enum { name: String, variant: String, fields: Vec<Val> },
    OptionVal(Option<Box<Val>>),
    ResultVal(Result<Box<Val>, Box<Val>>),
    Fn { func: String, caps: Vec<Val> },
    Unit,
}

impl Val {
    fn type_name(&self) -> String {
        match self {
            Val::I64(_) => "i64".to_string(),
            Val::F64(_) => "f64".to_string(),
            Val::Bool(_) => "bool".to_string(),
            Val::String(_) => "string".to_string(),
            Val::Array(_) => "array".to_string(),
            Val::Map(_) => "map".to_string(),
            Val::Struct { name, .. } => name.clone(),
            Val::Enum { name, .. } => name.clone(),
            Val::OptionVal(_) => "Option".to_string(),
            Val::ResultVal(_) => "Result".to_string(),
            Val::Fn { .. } => "fn".to_string(),
            Val::Unit => "()".to_string(),
        }
    }
    fn as_i64(&self) -> Result<i64, MoroError> { match self { Val::I64(v)=>Ok(*v), _=>Err(MoroError::runtime(format!("expected i64, got {}", self.type_name()))) } }
    fn as_f64(&self) -> Result<f64, MoroError> { match self { Val::F64(v)=>Ok(*v), Val::I64(v)=>Ok(*v as f64), _=>Err(MoroError::runtime(format!("expected number (i64 or f64), got {}", self.type_name()))) } }
    fn as_bool(&self) -> Result<bool, MoroError> { match self { Val::Bool(v)=>Ok(*v), _=>Err(MoroError::runtime(format!("expected bool, got {}", self.type_name()))) } }
}

fn builtin_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "args" | "read_line" | "None" | "map_new" => (0, 0),
        "len" | "clone" | "abs" | "sign" | "to_string" | "__to_string" | "Some" | "Ok" | "Err"
        | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap" | "read_file" | "file_exists"
        | "env_get" | "exit" | "panic" | "trim" | "parse_int" | "to_upper" | "to_lower"
        | "__unwrap_some" | "__unwrap_ok" | "__unwrap_err" | "sqrt" | "sort" | "parse_float" | "is_empty" | "map_keys" | "map_values" | "keys" | "values" | "reverse" => (1, 1),
        "assert" => (1, 2),
        "min" | "max" | "pow" | "unwrap_or" | "ok_or" | "expect" | "write_file" | "contains"
        | "starts_with" | "ends_with" | "split" | "join" | "char_at" | "index_of" | "push" | "map_get" | "map_contains" | "map_remove" | "repeat" | "__is_struct" => (2, 2),
        "clamp" | "replace" | "substring" | "map_insert" => (3, 3),
        _ => return None,
    })
}

fn wrap_index(idx: i64, len: usize) -> Option<usize> {
    let n = len as i64;
    let i = if idx < 0 { n + idx } else { idx };
    if i >= 0 && (i as usize) < len { Some(i as usize) } else { None }
}

pub fn run_bc(program: &BcProgram, program_args: &[String]) -> Result<(), MoroError> {
    let main = program.functions.get("main").ok_or_else(|| MoroError::runtime("missing main"))?;
    let mut vm = Vm { program, program_args: program_args.to_vec() };
    vm.call_fn(main, vec![])?;
    Ok(())
}

struct Vm<'a> { program: &'a BcProgram, program_args: Vec<String> }

impl<'a> Vm<'a> {
    fn pop(stack: &mut Vec<Val>) -> Result<Val, MoroError> {
        stack.pop().ok_or_else(|| MoroError::runtime("bytecode stack underflow"))
    }

    fn call_builtin(&self, name: &str, args: Vec<Val>) -> Result<Val, MoroError> {
        Ok(match name {
                        "len" => match &args[0] { Val::Array(a)=>Val::I64(a.len() as i64), Val::Map(m)=>Val::I64(m.borrow().len() as i64), Val::String(s)=>Val::I64(s.chars().count() as i64), _=>return Err(MoroError::runtime("len bad arg")) },
                        "clone" => match &args[0] { Val::Map(_) => deep_clone_val(&args[0]), other => other.clone() },
                        "map_new" => Val::Map(Rc::new(RefCell::new(Vec::new()))),
                        "map_insert" => match &args[0] { Val::Map(m) => { let mut e = m.borrow_mut(); if let Some(p) = e.iter_mut().find(|(k, _)| map_key_eq_val(k, &args[1])) { p.1 = args[2].clone(); } else { e.push((args[1].clone(), args[2].clone())); } Val::Unit } _ => return Err(MoroError::runtime("map_insert() expects (map, key, value)")) },
                        "map_get" => match &args[0] { Val::Map(m) => { let e = m.borrow(); match e.iter().find(|(k, _)| map_key_eq_val(k, &args[1])) { Some((_, v)) => Val::OptionVal(Some(Box::new(v.clone()))), None => Val::OptionVal(None) } } _ => return Err(MoroError::runtime("map_get() expects (map, key)")) },
                        "map_contains" => match &args[0] { Val::Map(m) => Val::Bool(m.borrow().iter().any(|(k, _)| map_key_eq_val(k, &args[1]))), _ => return Err(MoroError::runtime("map_contains() expects (map, key)")) },
                        "map_remove" => match &args[0] { Val::Map(m) => { let mut e = m.borrow_mut(); match e.iter().position(|(k, _)| map_key_eq_val(k, &args[1])) { Some(i) => Val::OptionVal(Some(Box::new(e.remove(i).1))), None => Val::OptionVal(None) } } _ => return Err(MoroError::runtime("map_remove() expects (map, key)")) },
                        "sort" => match &args[0] { Val::Array(a) => { let mut items = a.clone(); items.sort_by(cmp_val); Val::Array(items) } _ => return Err(MoroError::runtime("sort() expects array")) },
                        "sqrt" => match &args[0] { Val::I64(n) => Val::F64((*n as f64).sqrt()), Val::F64(n) => Val::F64(n.sqrt()), _ => return Err(MoroError::runtime("sqrt() expects a number")) },
                        "abs" => match &args[0] {
                            Val::I64(n) => Val::I64(n.wrapping_abs()),
                            Val::F64(n) => Val::F64(n.abs()),
                            _ => return Err(MoroError::runtime("abs() expects i32, i64 or f64")),
                        },
                        "min" => match (&args[0], &args[1]) {
                            (Val::I64(a), Val::I64(b)) => Val::I64(*a.min(b)),
                            (Val::F64(a), Val::F64(b)) => Val::F64(a.min(*b)),
                            (Val::F64(a), Val::I64(b)) => Val::F64(a.min(*b as f64)),
                            (Val::I64(a), Val::F64(b)) => Val::F64((*a as f64).min(*b)),
                            _ => return Err(MoroError::runtime("min() expects two numbers (i32, i64 or f64; same kind unless one is f64)")),
                        },
                        "max" => match (&args[0], &args[1]) {
                            (Val::I64(a), Val::I64(b)) => Val::I64(*a.max(b)),
                            (Val::F64(a), Val::F64(b)) => Val::F64(a.max(*b)),
                            (Val::F64(a), Val::I64(b)) => Val::F64(a.max(*b as f64)),
                            (Val::I64(a), Val::F64(b)) => Val::F64((*a as f64).max(*b)),
                            _ => return Err(MoroError::runtime("max() expects two numbers (i32, i64 or f64; same kind unless one is f64)")),
                        },
                        "clamp" => {
                            if matches!(&args[0], Val::F64(_)) || matches!(&args[1], Val::F64(_)) || matches!(&args[2], Val::F64(_)) {
                                match (args[0].as_f64(), args[1].as_f64(), args[2].as_f64()) {
                                    (Ok(x), Ok(lo), Ok(hi)) => Val::F64(x.max(lo).min(hi)),
                                    _ => return Err(MoroError::runtime("clamp() expects three numbers (i32, i64 or f64; same kind unless one is f64)")),
                                }
                            } else {
                                match (&args[0], &args[1], &args[2]) {
                                    (Val::I64(x), Val::I64(lo), Val::I64(hi)) => Val::I64((*x).max(*lo).min(*hi)),
                                    _ => return Err(MoroError::runtime("clamp() expects three numbers (i32, i64 or f64; same kind unless one is f64)")),
                                }
                            }
                        },
                        "sign" => match &args[0] {
                            Val::I64(n) => Val::I64(n.signum()),
                            Val::F64(n) => Val::F64(if *n > 0.0 { 1.0 } else if *n < 0.0 { -1.0 } else { 0.0 }),
                            _ => return Err(MoroError::runtime("sign() expects i32, i64 or f64")),
                        },
                        "pow" => match (&args[0], &args[1]) {
                            (Val::I64(b), Val::I64(e)) => {
                                if *e < 0 { return Err(MoroError::runtime("pow() exponent must be >= 0")); }
                                let mut r: i64 = 1;
                                let mut bb = *b;
                                let mut ee = *e as u64;
                                while ee > 0 { if ee & 1 == 1 { r = r.wrapping_mul(bb); } bb = bb.wrapping_mul(bb); ee >>= 1; }
                                Val::I64(r)
                            }
                            _ => return Err(MoroError::runtime("pow() expects two integers")),
                        },
                        "__to_string" | "to_string" => Val::String(fmt_val(&args[0])),
                        "Some" => Val::OptionVal(Some(Box::new(args[0].clone()))),
                        "None" => Val::OptionVal(None),
                        "Ok" => Val::ResultVal(Ok(Box::new(args[0].clone()))),
                        "Err" => Val::ResultVal(Err(Box::new(args[0].clone()))),
                        "is_some" => match &args[0] { Val::OptionVal(Some(_))=>Val::Bool(true), Val::OptionVal(None)=>Val::Bool(false), _=>return Err(MoroError::runtime("is_some expects Option")) },
                        "is_none" => match &args[0] { Val::OptionVal(None)=>Val::Bool(true), Val::OptionVal(Some(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_none expects Option")) },
                        "is_ok" => match &args[0] { Val::ResultVal(Ok(_))=>Val::Bool(true), Val::ResultVal(Err(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_ok expects Result")) },
                        "is_err" => match &args[0] { Val::ResultVal(Err(_))=>Val::Bool(true), Val::ResultVal(Ok(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_err expects Result")) },
                        "unwrap_or" => match &args[0] { Val::OptionVal(Some(v))=>*v.clone(), Val::OptionVal(None)=>args[1].clone(), _=>return Err(MoroError::runtime("unwrap_or expects Option")) },
                        "ok_or" => match &args[0] { Val::OptionVal(Some(v))=>Val::ResultVal(Ok(v.clone())), Val::OptionVal(None)=>Val::ResultVal(Err(Box::new(args[1].clone()))), _=>return Err(MoroError::runtime("ok_or expects Option")) },
                        "unwrap" => match &args[0] {
                            Val::OptionVal(Some(v)) => *v.clone(),
                            Val::OptionVal(None) => return Err(MoroError::runtime("unwrap() called on None")),
                            Val::ResultVal(Ok(v)) => *v.clone(),
                            Val::ResultVal(Err(e)) => return Err(MoroError::runtime(format!("unwrap() called on Err({})", fmt_val(e)))),
                            _ => return Err(MoroError::runtime("unwrap() expects Option or Result")),
                        },
                        "expect" => {
                            let msg = match &args[1] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("expect() msg must be string")) };
                            match &args[0] {
                                Val::OptionVal(Some(v)) => *v.clone(),
                                Val::OptionVal(None) => return Err(MoroError::runtime(format!("expect(): {}", msg))),
                                Val::ResultVal(Ok(v)) => *v.clone(),
                                Val::ResultVal(Err(e)) => return Err(MoroError::runtime(format!("expect(): {}: Err({})", msg, fmt_val(e)))),
                                _ => return Err(MoroError::runtime("expect() expects Option or Result")),
                            }
                        },
                        "read_file" => {
                            let p = match &args[0] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("read_file() path must be string")) };
                            match std::fs::read_to_string(&p) {
                                Ok(s) => Val::ResultVal(Ok(Box::new(Val::String(s)))),
                                Err(e) => {
                                    let msg = if e.kind() == std::io::ErrorKind::InvalidData { "stream did not contain valid UTF-8".to_string() } else { "cannot open file".to_string() };
                                    Val::ResultVal(Err(Box::new(Val::String(msg))))
                                }
                            }
                        },
                        "write_file" => {
                            let p = match &args[0] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("write_file() path must be string")) };
                            let c = match &args[1] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("write_file() content must be string")) };
                            match std::fs::write(&p, c) {
                                Ok(_) => Val::ResultVal(Ok(Box::new(Val::Bool(true)))),
                                Err(_) => Val::ResultVal(Err(Box::new(Val::String("cannot open file for writing".to_string())))),
                            }
                        },
                        "file_exists" => {
                            let p = match &args[0] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("file_exists() path must be string")) };
                            Val::Bool(std::path::Path::new(&p).exists())
                        },
                        "args" => {
                            Val::Array(self.program_args.iter().map(|s| Val::String(s.clone())).collect())
                        }
                        "assert" => {
                            let ok = match &args[0] { Val::Bool(b)=>*b, _=>return Err(MoroError::runtime("assert() condition must be bool")) };
                            if !ok {
                                let msg = if args.len() > 1 { match &args[1] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("assert() message must be string")) } } else { "assertion failed".to_string() };
                                return Err(MoroError::runtime(msg));
                            }
                            Val::Unit
                        },
                        "env_get" => {
                            let n = match &args[0] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("env_get() name must be string")) };
                            match std::env::var(&n) {
                                Ok(v) => Val::OptionVal(Some(Box::new(Val::String(v)))),
                                Err(_) => Val::OptionVal(None),
                            }
                        },
                        "read_line" => {
                            let mut line = String::new();
                            match std::io::stdin().read_line(&mut line) {
                                Ok(0) => Val::ResultVal(Err(Box::new(Val::String("EOF".to_string())))),
                                Ok(_) => {
                                    if line.ends_with('\n') { line.pop(); if line.ends_with('\r') { line.pop(); } }
                                    Val::ResultVal(Ok(Box::new(Val::String(line))))
                                }
                                Err(e) => Val::ResultVal(Err(Box::new(Val::String(e.to_string())))),
                            }
                        },
                        "exit" => {
                            let code = match &args[0] { Val::I64(n)=>*n as i32, _=>return Err(MoroError::runtime("exit() code must be i32/i64")) };
                            std::process::exit(code);
                        },
                        "panic" => {
                            let msg = match &args[0] { Val::String(s)=>s.clone(), _=>return Err(MoroError::runtime("panic() message must be string")) };
                            return Err(MoroError::runtime(msg));
                        },
                        "contains" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::String(sub)) => Val::Bool(s.contains(sub.as_str())),
                                _ => return Err(MoroError::runtime("contains() expects (string,string)")),
                            }
                        },
                        "starts_with" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::String(p)) => Val::Bool(s.starts_with(p.as_str())),
                                _ => return Err(MoroError::runtime("starts_with() expects (string,string)")),
                            }
                        },
                        "ends_with" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::String(p)) => Val::Bool(s.ends_with(p.as_str())),
                                _ => return Err(MoroError::runtime("ends_with() expects (string,string)")),
                            }
                        },
                        "trim" => {
                            match &args[0] { Val::String(s) => Val::String(s.trim().to_string()), _ => return Err(MoroError::runtime("trim() expects string")) }
                        },
                        "to_upper" => {
                            match &args[0] { Val::String(s) => Val::String(s.to_uppercase()), _ => return Err(MoroError::runtime("to_upper() expects string")) }
                        },
                        "to_lower" => {
                            match &args[0] { Val::String(s) => Val::String(s.to_lowercase()), _ => return Err(MoroError::runtime("to_lower() expects string")) }
                        },
                        "repeat" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::I64(n)) => {
                                    if *n < 0 { return Err(MoroError::runtime("repeat() count must be non-negative")); }
                                    Val::String(s.repeat(*n as usize))
                                },
                                _ => return Err(MoroError::runtime("repeat() expects (string,int)")),
                            }
                        },
                        "replace" => {
                            match (&args[0], &args[1], &args[2]) {
                                (Val::String(s), Val::String(from), Val::String(to)) => Val::String(s.replace(from.as_str(), to)),
                                _ => return Err(MoroError::runtime("replace() expects (string,string,string)")),
                            }
                        },
                        "split" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::String(sep)) => Val::Array(s.split(sep.as_str()).map(|p| Val::String(p.to_string())).collect()),
                                _ => return Err(MoroError::runtime("split() expects (string,string)")),
                            }
                        },
                        "join" => {
                            match (&args[0], &args[1]) {
                                (Val::Array(items), Val::String(sep)) => {
                                    let mut out: Vec<String> = Vec::new();
                                    for it in items { match it { Val::String(s)=>out.push(s.clone()), _=>return Err(MoroError::runtime("join() expects [string]")) } }
                                    Val::String(out.join(sep.as_str()))
                                }
                                _ => return Err(MoroError::runtime("join() expects ([string],string)")),
                            }
                        },
                        "char_at" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::I64(i)) => {
                                    if *i < 0 { Val::OptionVal(None) }
                                    else { Val::OptionVal(s.chars().nth(*i as usize).map(|c| Box::new(Val::String(c.to_string())))) }
                                }
                                _ => return Err(MoroError::runtime("char_at() expects (string,int)")),
                            }
                        },
                        "substring" => {
                            match (&args[0], &args[1], &args[2]) {
                                (Val::String(s), Val::I64(start), Val::I64(len)) => {
                                    let chars: Vec<char> = s.chars().collect();
                                    if *start < 0 || *len < 0 || (*start as usize) + (*len as usize) > chars.len() {
                                        return Err(MoroError::runtime(format!("substring() out of bounds: start={}, len={}, char_len={}", start, len, chars.len())));
                                    }
                                    Val::String(chars[(*start as usize)..((*start as usize)+(*len as usize))].iter().collect())
                                }
                                _ => return Err(MoroError::runtime("substring() expects (string,int,int)")),
                            }
                        },
                        "index_of" => {
                            match (&args[0], &args[1]) {
                                (Val::String(s), Val::String(needle)) => {
                                    if needle.is_empty() { Val::I64(0) }
                                    else {
                                        let chars: Vec<char> = s.chars().collect();
                                        let n: Vec<char> = needle.chars().collect();
                                        let mut found: i64 = -1;
                                        if n.len() <= chars.len() {
                                            for i in 0..=(chars.len()-n.len()) { if chars[i..i+n.len()] == n[..] { found = i as i64; break; } }
                                        }
                                        Val::I64(found)
                                    }
                                }
                                _ => return Err(MoroError::runtime("index_of() expects (string,string)")),
                            }
                        },
                        "parse_int" => {
                            match &args[0] {
                                Val::String(s) => match s.trim().parse::<i64>() {
                                    Ok(v) => Val::ResultVal(Ok(Box::new(Val::I64(v)))),
                                    Err(_) => Val::ResultVal(Err(Box::new(Val::String("invalid integer".to_string())))),
                                },
                                _ => return Err(MoroError::runtime("parse_int() expects string")),
                            }
                        },
                        "is_empty" => match &args[0] { Val::Array(a)=>Val::Bool(a.is_empty()), Val::Map(m)=>Val::Bool(m.borrow().is_empty()), Val::String(s)=>Val::Bool(s.is_empty()), _=>return Err(MoroError::runtime("is_empty() expects array, string or map")) },
                        "parse_float" => {
                            match &args[0] {
                                Val::String(s) => match s.trim().parse::<f64>() {
                                    Ok(v) => Val::ResultVal(Ok(Box::new(Val::F64(v)))),
                                    Err(_) => Val::ResultVal(Err(Box::new(Val::String("invalid float".to_string())))),
                                },
                                _ => return Err(MoroError::runtime("parse_float() expects string")),
                            }
                        },
                        "map_keys" | "keys" => match &args[0] { Val::Map(m)=>Val::Array(m.borrow().iter().map(|(k, _)| k.clone()).collect()), _=>return Err(MoroError::runtime("map_keys() expects map")) },
                        "map_values" | "values" => match &args[0] { Val::Map(m)=>Val::Array(m.borrow().iter().map(|(_, v)| v.clone()).collect()), _=>return Err(MoroError::runtime("map_values() expects map")) },
                        "reverse" => match &args[0] { Val::Array(a)=>{ let mut items=a.clone(); items.reverse(); Val::Array(items) } _=>return Err(MoroError::runtime("reverse() expects array")) },
                        "__is_struct" => Val::Bool(matches!((&args[0], &args[1]), (Val::Struct { name, .. }, Val::String(s)) if name == s)),
                        "__unwrap_some" => match &args[0] { Val::OptionVal(Some(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_some failed")) },
                        "__unwrap_ok" => match &args[0] { Val::ResultVal(Ok(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_ok failed")) },
                        "__unwrap_err" => match &args[0] { Val::ResultVal(Err(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_err failed")) },
                        "push" => match &args[0] { Val::Array(a)=>{ let mut na=a.clone(); na.push(args[1].clone()); Val::Array(na) }, _=>return Err(MoroError::runtime("push expects array")) },
                        _ => return Err(MoroError::runtime(format!("unknown builtin '{}'", name))),
                    })
    }

    fn call_fn(&mut self, f: &BcFunction, args: Vec<Val>) -> Result<Val, MoroError> {
        if args.len() != f.params.len() {
            return Err(MoroError::runtime(format!("function '{}' expects {} argument(s), got {}", f.name, f.params.len(), args.len())));
        }
        let mut locals = vec![Val::Unit; f.local_count.max(args.len())];
        for (i,a) in args.into_iter().enumerate() { if i < locals.len() { locals[i]=a; } else { locals.push(a); } }
        let mut stack: Vec<Val> = Vec::new();
        let mut ip: usize = 0;
        let ops = &f.chunk.ops;
        while ip < ops.len() {
            let cur_ip = ip;
            let op = ops[ip].clone();
            ip += 1;
            match self.exec_op(f, &mut locals, &mut stack, &mut ip, op) {
                Ok(Some(v)) => return Ok(v),
                Ok(None) => {}
                Err(mut e) => {
                    if e.span.is_none() && !f.path.is_empty()
                        && let Some(&(l, c)) = f.chunk.spans.get(cur_ip) {
                        e.span = Some(Span::new(&f.path, l as usize, c as usize));
                    }
                    return Err(e);
                }
            }
        }
        Ok(Val::Unit)
    }

    fn exec_op(&mut self, f: &BcFunction, locals: &mut Vec<Val>, stack: &mut Vec<Val>, ip: &mut usize, op: Op) -> Result<Option<Val>, MoroError> {
            match op {
                Op::Const(i) => {
                    let c = f.chunk.consts.get(i as usize).ok_or_else(|| MoroError::runtime("bytecode const index out of bounds"))?;
                    stack.push(match c { Const::I64(v)=>Val::I64(*v), Const::Bool(v)=>Val::Bool(*v), Const::String(s)=>Val::String(s.clone()), Const::F64(v)=>Val::F64(*v), Const::Unit=>Val::Unit });
                }
                Op::Pop => { Self::pop(&mut *stack)?; }
                Op::Dup => { let v = stack.last().ok_or_else(|| MoroError::runtime("bytecode stack underflow"))?.clone(); stack.push(v); }
                Op::Load(i) => { let v = locals.get(i as usize).ok_or_else(|| MoroError::runtime(format!("unknown local index {}", i)))?.clone(); stack.push(v); }
                Op::Store(i) => { let v=Self::pop(&mut *stack)?; let idx=i as usize; if idx>=locals.len(){locals.resize(idx+1,Val::Unit);} locals[idx]=v; }
                Op::DefLocal(_) => {}
                Op::Add => {
                    let b = Self::pop(&mut *stack)?;
                    let a = Self::pop(&mut *stack)?;
                    match (&a, &b) {
                        (Val::I64(x), Val::I64(y)) => stack.push(Val::I64(x.wrapping_add(*y))),
                        (Val::F64(x), Val::F64(y)) => stack.push(Val::F64(x + y)),
                        (Val::F64(x), Val::I64(y)) => stack.push(Val::F64(x + *y as f64)),
                        (Val::I64(x), Val::F64(y)) => stack.push(Val::F64(*x as f64 + y)),
                        (Val::String(x), Val::String(y)) => stack.push(Val::String(format!("{}{}", x, y))),
                        _ => return Err(MoroError::runtime(format!("invalid + for {} and {}", fmt_val(&a), fmt_val(&b)))),
                    }
                }
                Op::Sub => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    if matches!(a, Val::F64(_)) || matches!(b, Val::F64(_)) { stack.push(Val::F64(a.as_f64()? - b.as_f64()?)); }
                    else { stack.push(Val::I64(a.as_i64()?.wrapping_sub(b.as_i64()?))); }
                }
                Op::Mul => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    match (&a, &b) {
                        (Val::String(s), Val::I64(n)) => { if *n < 0 { return Err(MoroError::runtime("string * count must be non-negative")); } stack.push(Val::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                        (Val::I64(n), Val::String(s)) => { if *n < 0 { return Err(MoroError::runtime("string * count must be non-negative")); } stack.push(Val::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                        _ if matches!(a, Val::F64(_)) || matches!(b, Val::F64(_)) => stack.push(Val::F64(a.as_f64()? * b.as_f64()?)),
                        _ => stack.push(Val::I64(a.as_i64()?.wrapping_mul(b.as_i64()?))),
                    }
                }
                Op::Div => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    if matches!(a, Val::F64(_)) || matches!(b, Val::F64(_)) {
                        let bf = b.as_f64()?;
                        if bf == 0.0 { return Err(MoroError::runtime("division by zero")); }
                        stack.push(Val::F64(a.as_f64()? / bf));
                    } else {
                        let bi = b.as_i64()?; let ai = a.as_i64()?;
                        if bi == 0 { return Err(MoroError::runtime("division by zero")); }
                        stack.push(Val::I64(ai.wrapping_div(bi)));
                    }
                }
                Op::Mod => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    if matches!(a, Val::F64(_)) || matches!(b, Val::F64(_)) {
                        let bf = b.as_f64()?;
                        if bf == 0.0 { return Err(MoroError::runtime("modulo by zero")); }
                        stack.push(Val::F64(a.as_f64()? % bf));
                    } else {
                        let bi = b.as_i64()?; let ai = a.as_i64()?;
                        if bi == 0 { return Err(MoroError::runtime("modulo by zero")); }
                        stack.push(Val::I64(ai.wrapping_rem(bi)));
                    }
                }
                Op::Eq => { let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?; stack.push(Val::Bool(eq_val(&a,&b)?)); }
                Op::NotEq => { let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?; stack.push(Val::Bool(!eq_val(&a,&b)?)); }
                Op::Lt => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    let r = match (&a,&b) {
                        (Val::I64(a),Val::I64(b)) => a<b,
                        (Val::F64(a),Val::F64(b)) => a.partial_cmp(b).map(|o| o == std::cmp::Ordering::Less).unwrap_or(false),
                        (Val::F64(a),Val::I64(b)) => (*a).partial_cmp(&(*b as f64)).map(|o| o == std::cmp::Ordering::Less).unwrap_or(false),
                        (Val::I64(a),Val::F64(b)) => (*a as f64).partial_cmp(b).map(|o| o == std::cmp::Ordering::Less).unwrap_or(false),
                        (Val::String(a),Val::String(b)) => a<b,
                        _ => return Err(MoroError::runtime(format!("cannot order {} and {} (expected both i64 or both string)", a.type_name(), b.type_name()))),
                    };
                    stack.push(Val::Bool(r));
                }
                Op::LtEq => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    let r = match (&a,&b) {
                        (Val::I64(a),Val::I64(b)) => a<=b,
                        (Val::F64(a),Val::F64(b)) => a.partial_cmp(b).map(|o| matches!(o, std::cmp::Ordering::Less | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::F64(a),Val::I64(b)) => (*a).partial_cmp(&(*b as f64)).map(|o| matches!(o, std::cmp::Ordering::Less | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::I64(a),Val::F64(b)) => (*a as f64).partial_cmp(b).map(|o| matches!(o, std::cmp::Ordering::Less | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::String(a),Val::String(b)) => a<=b,
                        _ => return Err(MoroError::runtime(format!("cannot order {} and {} (expected both i64 or both string)", a.type_name(), b.type_name()))),
                    };
                    stack.push(Val::Bool(r));
                }
                Op::Gt => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    let r = match (&a,&b) {
                        (Val::I64(a),Val::I64(b)) => a>b,
                        (Val::F64(a),Val::F64(b)) => a.partial_cmp(b).map(|o| o == std::cmp::Ordering::Greater).unwrap_or(false),
                        (Val::F64(a),Val::I64(b)) => (*a).partial_cmp(&(*b as f64)).map(|o| o == std::cmp::Ordering::Greater).unwrap_or(false),
                        (Val::I64(a),Val::F64(b)) => (*a as f64).partial_cmp(b).map(|o| o == std::cmp::Ordering::Greater).unwrap_or(false),
                        (Val::String(a),Val::String(b)) => a>b,
                        _ => return Err(MoroError::runtime(format!("cannot order {} and {} (expected both i64 or both string)", a.type_name(), b.type_name()))),
                    };
                    stack.push(Val::Bool(r));
                }
                Op::GtEq => {
                    let b=Self::pop(&mut *stack)?; let a=Self::pop(&mut *stack)?;
                    let r = match (&a,&b) {
                        (Val::I64(a),Val::I64(b)) => a>=b,
                        (Val::F64(a),Val::F64(b)) => a.partial_cmp(b).map(|o| matches!(o, std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::F64(a),Val::I64(b)) => (*a).partial_cmp(&(*b as f64)).map(|o| matches!(o, std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::I64(a),Val::F64(b)) => (*a as f64).partial_cmp(b).map(|o| matches!(o, std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)).unwrap_or(false),
                        (Val::String(a),Val::String(b)) => a>=b,
                        _ => return Err(MoroError::runtime(format!("cannot order {} and {} (expected both i64 or both string)", a.type_name(), b.type_name()))),
                    };
                    stack.push(Val::Bool(r));
                }
                Op::Neg => {
                    let a=Self::pop(&mut *stack)?;
                    match a { Val::F64(n)=>stack.push(Val::F64(-n)), v=>stack.push(Val::I64(v.as_i64()?.wrapping_neg())) }
                }
                Op::Not => { let a=Self::pop(&mut *stack)?.as_bool()?; stack.push(Val::Bool(!a)); }
                Op::Jump(t) => { *ip = t; }
                Op::JumpIfFalse(t) => { let c=Self::pop(&mut *stack)?.as_bool()?; if !c { *ip=t; } }
                Op::Call { name, argc } => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(Self::pop(&mut *stack)?); } args.reverse();
                    let callee = self.program.functions.get(&name).ok_or_else(|| MoroError::runtime(format!("unknown function '{}'", name)))?;
                    let r = self.call_fn(callee, args)?;
                    stack.push(r);
                }
                    Op::CallClosure { argc } => {
                        let mut args = Vec::new();
                        for _ in 0..argc { args.push(Self::pop(&mut *stack)?); }
                        args.reverse();
                        let closure = Self::pop(&mut *stack)?;
                        match closure {
                            Val::Fn { func, caps } => {
                                let callee = self.program.functions.get(&func).ok_or_else(|| MoroError::runtime(format!("unknown function '{}'", func)))?;
                                let mut full: Vec<Val> = caps.iter().map(deep_clone_val).collect();
                                full.extend(args);
                                let r = self.call_fn(callee, full)?;
                                stack.push(r);
                            }
                            other => return Err(MoroError::runtime(format!("cannot call non-function value of type {}", other.type_name()))),
                        }
                    }
                Op::CallBuiltin { name, argc } => {
                    if let Some((lo, hi)) = builtin_arity(&name) {
                        let got = argc as usize;
                        if got < lo || got > hi {
                            let exp = if lo == hi { format!("{}", lo) } else { format!("{} or {}", lo, hi) };
                            return Err(MoroError::runtime(format!("{}() expects {} argument(s), got {}", name, exp, got)));
                        }
                    }
                    let mut args = Vec::new(); for _ in 0..argc { args.push(Self::pop(&mut *stack)?); } args.reverse();
                    let r = self.call_builtin(&name, args)?;
                    stack.push(r);
                }
                Op::Print(argc) => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(Self::pop(&mut *stack)?); } args.reverse();
                    let s = args.iter().map(fmt_val).collect::<Vec<_>>().join(" ");
                    println!("{}", s);
                }
                    Op::MakeClosure { func, argc } => {
                        let mut caps = Vec::new();
                        for _ in 0..argc { caps.push(Self::pop(&mut *stack)?); }
                        caps.reverse();
                        let caps: Vec<Val> = caps.iter().map(deep_clone_val).collect();
                        stack.push(Val::Fn { func, caps });
                    }
                Op::MakeArray(n) => { let mut items=Vec::new(); for _ in 0..n { items.push(Self::pop(&mut *stack)?); } items.reverse(); stack.push(Val::Array(items)); }
                Op::IndexGet => {
                    let idx = Self::pop(&mut *stack)?.as_i64()?; let target = Self::pop(&mut *stack)?;
                    match target { Val::Array(a)=>{ let i=wrap_index(idx, a.len()).ok_or_else(|| MoroError::runtime(format!("index out of bounds: {} for len {}", idx, a.len())))?; stack.push(a[i].clone()); }, Val::String(s)=>{ let chars: Vec<char> = s.chars().collect(); let i=wrap_index(idx, chars.len()).ok_or_else(|| MoroError::runtime(format!("index out of bounds: {} for len {}", idx, chars.len())))?; stack.push(Val::String(chars[i].to_string())); }, other=>return Err(MoroError::runtime(format!("cannot index {}: expected an array or string", other.type_name()))) }
                }
                Op::IndexSet => {
                    let val=Self::pop(&mut *stack)?; let idx=Self::pop(&mut *stack)?.as_i64()?; let target=Self::pop(&mut *stack)?;
                    match target { Val::Array(mut a)=>{ let i=wrap_index(idx, a.len()).ok_or_else(|| MoroError::runtime(format!("index out of bounds: {} for len {}", idx, a.len())))?; a[i]=val; stack.push(Val::Array(a)); }, Val::String(_)=>return Err(MoroError::runtime("cannot assign to an index of a string: strings are immutable")), other=>return Err(MoroError::runtime(format!("cannot index {}: expected an array or string", other.type_name()))) }
                }
                Op::ArrayPop(i) => {
                    let idx = i as usize;
                    if idx >= locals.len() { return Err(MoroError::runtime("pop: undefined local")); }
                    let arr = locals[idx].clone();
                    match arr {
                        Val::Array(mut a) => {
                            let popped = a.pop().map(|v| Val::OptionVal(Some(Box::new(v)))).unwrap_or(Val::OptionVal(None));
                            locals[idx] = Val::Array(a);
                            stack.push(popped);
                        }
                        _ => return Err(MoroError::runtime("pop expects array")),
                    }
                }
                Op::MakeStruct { name, fields } => {
                    let mut vals = Vec::new();
                    for _ in 0..fields.len() { vals.push(Self::pop(&mut *stack)?); }
                    vals.reverse();
                    let mut sf = Vec::new();
                    for (k, v) in fields.iter().zip(vals) { sf.push((k.clone(), v)); }
                    stack.push(Val::Struct { name, fields: sf });
                }
                Op::MakeEnum { name, variant, argc } => {
                    let mut vals = Vec::new();
                    for _ in 0..argc { vals.push(Self::pop(&mut *stack)?); }
                    vals.reverse();
                    stack.push(Val::Enum { name, variant, fields: vals });
                }
                Op::EnumField(idx) => {
                    let target = Self::pop(&mut *stack)?;
                    match target {
                        Val::Enum { fields, .. } => {
                            let v = fields.into_iter().nth(idx as usize)
                                .ok_or_else(|| MoroError::runtime(format!("enum field index {} out of bounds", idx)))?;
                            stack.push(v);
                        }
                        _ => return Err(MoroError::runtime("enum field access on non-enum value".to_string())),
                    }
                }
                Op::CheckEnum { name, variant } => {
                    let target = Self::pop(&mut *stack)?;
                    let ok = match &target {
                        Val::Enum { name: n, variant: v, .. } => name_suffix_eq(n, &name) && *v == variant,
                        _ => false,
                    };
                    stack.push(Val::Bool(ok));
                }
                Op::FieldGet(field) => {
                    let target = Self::pop(&mut *stack)?;
                    match &target {
                        Val::Struct { name, fields } => {
                            let v = fields.iter().find(|(k,_)| k==&field).map(|(_,v)| v.clone()).ok_or_else(|| MoroError::runtime(format!("struct '{}' has no field '{}' (available fields: {})", name, field, fields.iter().map(|(k,_)| k.as_str()).collect::<Vec<_>>().join(", "))))?;
                            stack.push(v);
                        }
                        _ => return Err(MoroError::runtime(format!("cannot access field '{}' on {}: expected a struct value", field, target.type_name()))),
                    }
                }
                Op::FieldSet(field) => {
                    let val = Self::pop(&mut *stack)?;
                    let target = Self::pop(&mut *stack)?;
                    let tn = target.type_name();
                    match target {
                        Val::Struct { name, mut fields } => {
                            let mut found = false;
                            for (k,v) in fields.iter_mut() { if k==&field { *v = val.clone(); found = true; break; } }
                            if !found { return Err(MoroError::runtime(format!("struct '{}' has no field '{}' (available fields: {})", name, field, fields.iter().map(|(k,_)| k.as_str()).collect::<Vec<_>>().join(", ")))); }
                            stack.push(Val::Struct { name, fields });
                        }
                        _ => return Err(MoroError::runtime(format!("cannot access field '{}' on {}: expected a struct value", field, tn))),
                    }
                }
                Op::CallMethod { method, argc } => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(Self::pop(&mut *stack)?); } args.reverse();
                    let target = Self::pop(&mut *stack)?;
                    if matches!(&target, Val::String(_) | Val::Array(_)) || (matches!(&target, Val::Map(_)) && builtin_arity(&method).is_some()) {
                        if method == "push" || method == "pop" {
                            return Err(MoroError::runtime(format!("{}() method requires a mutable array variable, field, or index path as receiver", method)));
                        }
                        if let Some((lo, hi)) = builtin_arity(&method) {
                            let got = 1 + args.len();
                            if got < lo || got > hi {
                                let exp = if lo == hi { format!("{}", lo) } else { format!("{} or {}", lo, hi) };
                                return Err(MoroError::runtime(format!("{}() expects {} argument(s), got {}", method, exp, got)));
                            }
                        }
                        let mut call_args = Vec::with_capacity(1 + args.len());
                        call_args.push(target);
                        call_args.extend(args);
                        let r = self.call_builtin(&method, call_args)?;
                        stack.push(r);
                        return Ok(None);
                    }
                    let type_name = match &target { Val::Struct { name, .. } | Val::Enum { name, .. } => name.clone(), _ => return Err(MoroError::runtime(format!("cannot call method '{}' on {}: expected a struct value", method, target.type_name()))) };
                    let fname = mangle_method(&type_name, &method);
                    let callee = match self.program.functions.get(&fname) {
                        Some(f) => f,
                        None => {
                            if method == "clone" && argc == 0 {
                                let v = self.call_builtin("clone", vec![target])?;
                                stack.push(v);
                                return Ok(None);
                            }
                            let prefix = format!("{}__", type_name);
                            let mut avail: Vec<String> = self.program.functions.keys()
                                .filter_map(|k| k.strip_prefix(&prefix))
                                .filter(|s| !s.contains("__"))
                                .map(|s| s.to_string()).collect();
                            avail.sort();
                            let hint = if avail.is_empty() { String::new() } else { format!(" (available methods: {})", avail.join(", ")) };
                            return Err(MoroError::runtime(format!("unknown method '{}.{}'{}", type_name, method, hint)));
                        }
                    };
                    let mut call_args = Vec::with_capacity(1 + args.len());
                    call_args.push(target);
                    call_args.extend(args);
                    let r = self.call_fn(callee, call_args)?;
                    stack.push(r);
                }
                Op::Len => {
                    let v = Self::pop(&mut *stack)?;
                    match v {
                        Val::Array(a) => stack.push(Val::I64(a.len() as i64)),
                        Val::String(s) => stack.push(Val::I64(s.chars().count() as i64)),
                        _ => return Err(MoroError::runtime("len expects array or string")),
                    }
                }
                Op::TryUnwrap => {
                    let v = Self::pop(&mut *stack)?;
                    match v {
                        Val::ResultVal(Ok(inner)) => stack.push(*inner),
                        Val::ResultVal(Err(e)) => return Ok(Some(Val::ResultVal(Err(e)))),
                        Val::OptionVal(Some(inner)) => stack.push(*inner),
                        Val::OptionVal(None) => return Ok(Some(Val::OptionVal(None))),
                        other => return Err(MoroError::runtime(format!("`?` expects Option or Result, got {}", other.type_name()))),
                    }
                }
                Op::CoerceTo(ty) => { let v = Self::pop(&mut *stack)?; stack.push(coerce_val(v, &ty)); }
                Op::Ret => { return Ok(Some(Self::pop(stack)?)); }
                Op::Halt => return Ok(Some(Val::Unit)),
            }
        Ok(None)
    }
}

fn has_f64_leaf(ty: &TypeName) -> bool {
    match ty {
        TypeName::F64 => true,
        TypeName::Array(inner) | TypeName::Option(inner) => has_f64_leaf(inner),
        TypeName::Result(a, b) | TypeName::Map(a, b) => has_f64_leaf(a) || has_f64_leaf(b),
        _ => false,
    }
}

fn coerce_val(v: Val, ty: &TypeName) -> Val {
    match (ty, v) {
        (TypeName::F64, Val::I64(n)) => Val::F64(n as f64),
        (TypeName::Array(inner), Val::Array(items)) => Val::Array(items.into_iter().map(|x| coerce_val(x, inner)).collect()),
        (TypeName::Option(inner), Val::OptionVal(Some(x))) => Val::OptionVal(Some(Box::new(coerce_val(*x, inner)))),
        (TypeName::Result(ok_t, _), Val::ResultVal(Ok(x))) => Val::ResultVal(Ok(Box::new(coerce_val(*x, ok_t)))),
        (TypeName::Result(_, err_t), Val::ResultVal(Err(x))) => Val::ResultVal(Err(Box::new(coerce_val(*x, err_t)))),
        (TypeName::Map(kt, vt), Val::Map(m)) => Val::Map(Rc::new(RefCell::new(m.borrow().iter().map(|(k, val)| (coerce_val(k.clone(), kt), coerce_val(val.clone(), vt))).collect()))),
        (_, v) => v,
    }
}

fn deep_clone_val(v: &Val) -> Val {
    match v {
        Val::Map(m) => Val::Map(Rc::new(RefCell::new(m.borrow().iter().map(|(k, val)| (deep_clone_val(k), deep_clone_val(val))).collect()))),
        Val::Array(a) => Val::Array(a.iter().map(deep_clone_val).collect()),
        Val::Struct { name, fields } => Val::Struct { name: name.clone(), fields: fields.iter().map(|(k, val)| (k.clone(), deep_clone_val(val))).collect() },
        Val::Enum { name, variant, fields } => Val::Enum { name: name.clone(), variant: variant.clone(), fields: fields.iter().map(deep_clone_val).collect() },
        Val::OptionVal(o) => Val::OptionVal(o.as_ref().map(|x| Box::new(deep_clone_val(x)))),
        Val::ResultVal(r) => match r {
            Ok(x) => Val::ResultVal(Ok(Box::new(deep_clone_val(x)))),
            Err(x) => Val::ResultVal(Err(Box::new(deep_clone_val(x)))),
        },
        Val::Fn { func, caps } => Val::Fn { func: func.clone(), caps: caps.iter().map(deep_clone_val).collect() },
        other => other.clone(),
    }
}

fn map_key_eq_val(a: &Val, b: &Val) -> bool {
    eq_val(a, b).unwrap_or(false)
}

fn cmp_val(a: &Val, b: &Val) -> std::cmp::Ordering {
    let an = matches!(a, Val::F64(x) if x.is_nan());
    let bn = matches!(b, Val::F64(x) if x.is_nan());
    if an && bn { return std::cmp::Ordering::Equal; }
    if an { return std::cmp::Ordering::Greater; }
    if bn { return std::cmp::Ordering::Less; }
    match (a, b) {
        (Val::String(x), Val::String(y)) => x.cmp(y),
        (Val::I64(x), Val::I64(y)) => x.cmp(y),
        _ => match (a.as_f64(), b.as_f64()) {
            (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            _ => fmt_val(a).cmp(&fmt_val(b)),
        },
    }
}

fn name_suffix_eq(a: &str, b: &str) -> bool {
    if a == b { return true; }
    let suffix = |full: &str, plain: &str| {
        full.len() > plain.len() + 2 && full.ends_with(plain) && full.as_bytes()[full.len() - plain.len() - 2] == b':' && full.as_bytes()[full.len() - plain.len() - 1] == b':'
    };
    suffix(a, b) || suffix(b, a)
}

fn eq_val(a: &Val, b: &Val) -> Result<bool, MoroError> {
    if (matches!(a, Val::F64(_)) || matches!(b, Val::F64(_)))
        && let (Ok(x), Ok(y)) = (a.as_f64(), b.as_f64()) { return Ok(x == y); }
    match (a,b) {
        (Val::I64(a),Val::I64(b))=>Ok(a==b),
        (Val::Bool(a),Val::Bool(b))=>Ok(a==b),
        (Val::String(a),Val::String(b))=>Ok(a==b),
        (Val::Unit,Val::Unit)=>Ok(true),
        (Val::OptionVal(a), Val::OptionVal(b)) => match (a,b) { (None,None)=>Ok(true), (Some(a),Some(b))=>eq_val(a,b), _=>Ok(false) },
        (Val::ResultVal(a), Val::ResultVal(b)) => match (a,b) { (Ok(a),Ok(b))=>eq_val(a,b), (Err(a),Err(b))=>eq_val(a,b), _=>Ok(false) },
        (Val::Array(a), Val::Array(b)) => {
            if a.len() != b.len() { return Ok(false); }
            for (x,y) in a.iter().zip(b) { if !eq_val(x,y)? { return Ok(false); } }
            Ok(true)
        }
        (Val::Map(a), Val::Map(b)) => {
            let ea = a.borrow();
            let eb = b.borrow();
            if ea.len() != eb.len() { return Ok(false); }
            for ((ka, va), (kb, vb)) in ea.iter().zip(eb.iter()) {
                if !eq_val(ka, kb)? || !eq_val(va, vb)? { return Ok(false); }
            }
            Ok(true)
        }
        (Val::Struct { name: na, fields: fa }, Val::Struct { name: nb, fields: fb }) => {
            if !name_suffix_eq(na, nb) || fa.len() != fb.len() { return Ok(false); }
            for ((ka,va),(kb,vb)) in fa.iter().zip(fb) {
                if ka != kb || !eq_val(va,vb)? { return Ok(false); }
            }
            Ok(true)
        }
        (Val::Enum { name: na, variant: va, fields: fa }, Val::Enum { name: nb, variant: vb, fields: fb }) => {
            if !name_suffix_eq(na, nb) || va != vb || fa.len() != fb.len() { return Ok(false); }
            for (x,y) in fa.iter().zip(fb) {
                if !eq_val(x,y)? { return Ok(false); }
            }
            Ok(true)
        }
        (Val::Fn { func: fa, caps: ca }, Val::Fn { func: fb, caps: cb }) => {
            if fa != fb || ca.len() != cb.len() { Ok(false) } else {
                let mut eq = true;
                for (x, y) in ca.iter().zip(cb.iter()) { if !eq_val(x, y)? { eq = false; break; } }
                Ok(eq)
            }
        }
        _=>Err(MoroError::runtime(format!("cannot compare {} and {}", a.type_name(), b.type_name()))),
    }
}

fn fmt_val(v: &Val) -> String {
    match v {
        Val::I64(n)=>n.to_string(),
        Val::F64(n)=>n.to_string(),
        Val::Bool(b)=>b.to_string(),
        Val::String(s)=>s.clone(),
        Val::Array(a)=>format!("[{}]", a.iter().map(fmt_val).collect::<Vec<_>>().join(", ")),
        Val::Map(m)=>format!("{{{}}}", m.borrow().iter().map(|(k, v)| format!("{}: {}", fmt_val(k), fmt_val(v))).collect::<Vec<_>>().join(", ")),
        Val::Struct { name, fields } => {
            let inner = fields.iter().map(|(k,v)| format!("{}: {}", k, fmt_val(v))).collect::<Vec<_>>().join(", ");
            format!("{} {{ {} }}", name, inner)
        }
        Val::OptionVal(Some(v))=>format!("Some({})", fmt_val(v)),
        Val::OptionVal(None)=>"None".to_string(),
        Val::ResultVal(Ok(v))=>format!("Ok({})", fmt_val(v)),
        Val::ResultVal(Err(v))=>format!("Err({})", fmt_val(v)),
        Val::Unit=>"()".to_string(),
        Val::Fn { .. } => "<fn>".to_string(),
        Val::Enum { variant, fields, .. } => {
            if fields.is_empty() { variant.clone() }
            else { format!("{}({})", variant, fields.iter().map(fmt_val).collect::<Vec<_>>().join(", ")) }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct BcEnvelope {
    version: u32,
    program: BcProgram,
}

pub(crate) const BC_VERSION: u32 = 11;

/// Binary .morobc layout (v11): magic "MOROBC" + u32 LE version +
/// bincode payload of BcProgram. Older JSON files (versioned envelope or
/// raw BcProgram) are still readable when their version matches; JSON
/// files with a different version get a clean unsupported-version error.
const BC_MAGIC: &[u8] = b"MOROBC";

pub fn save_bc(program: &BcProgram, path: &str) -> Result<(), MoroError> {
    let mut data = Vec::with_capacity(10);
    data.extend_from_slice(BC_MAGIC);
    data.extend_from_slice(&BC_VERSION.to_le_bytes());
    let payload = bincode::serialize(program)
        .map_err(|e| MoroError::runtime(format!("failed to serialize bytecode: {}", e)))?;
    data.extend_from_slice(&payload);
    std::fs::write(path, data)
        .map_err(|e| MoroError::runtime(format!("failed to write bytecode '{}': {}", path, e)))?;
    Ok(())
}

pub fn load_bc(path: &str) -> Result<BcProgram, MoroError> {
    let data = std::fs::read(path)
        .map_err(|e| MoroError::runtime(format!("failed to read bytecode '{}': {}", path, e)))?;
    if data.starts_with(BC_MAGIC) {
        if data.len() < BC_MAGIC.len() + 4 {
            return Err(MoroError::runtime(format!("failed to deserialize bytecode '{}': truncated header", path)));
        }
        let ver = u32::from_le_bytes(data[BC_MAGIC.len()..BC_MAGIC.len() + 4].try_into().unwrap());
        if ver != BC_VERSION {
            return Err(MoroError::runtime(format!(
                "unsupported bytecode version {} (expected {})",
                ver, BC_VERSION
            )));
        }
        return bincode::deserialize(&data[BC_MAGIC.len() + 4..])
            .map_err(|e| MoroError::runtime(format!("failed to deserialize bytecode '{}': {}", path, e)));
    }
    // Legacy JSON format.
    // Version pre-check (clean error for old-format files even if their
    // payload no longer matches the current Deserialize shapes)
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&data)
        && let Some(ver) = v.get("version").and_then(|x| x.as_u64())
        && ver != BC_VERSION as u64
    {
        return Err(MoroError::runtime(format!(
            "unsupported bytecode version {} (expected {})",
            ver, BC_VERSION
        )));
    }
    // Versioned envelope
    if let Ok(env) = serde_json::from_slice::<BcEnvelope>(&data) {
        if env.version != BC_VERSION {
            return Err(MoroError::runtime(format!(
                "unsupported bytecode version {} (expected {})",
                env.version, BC_VERSION
            )));
        }
        return Ok(env.program);
    }
    // Legacy raw BcProgram
    serde_json::from_slice(&data)
        .map_err(|e| MoroError::runtime(format!("failed to deserialize bytecode '{}': {}", path, e)))
}
