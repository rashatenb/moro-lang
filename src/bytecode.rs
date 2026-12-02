use std::collections::HashMap;

use crate::ast::*;
use crate::error::{MoroError, Span};

#[derive(Debug, Clone)]
pub enum Const {
    I64(i64),
    Bool(bool),
    String(String),
    Unit,
}

#[derive(Debug, Clone)]
pub enum Op {
    Const(u16),
    Pop,
    Load(u16),
    Store(u16),
    DefLocal(u16), // ensure slot exists; no-op at runtime except bounds
    Add, Sub, Mul, Div,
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
    MakeStruct { name: String, fields: Vec<String> },
    FieldGet(String),
    FieldSet(String),
    Len,
    Halt,
}

#[derive(Debug, Clone, Default)]
pub struct Chunk {
    pub ops: Vec<Op>,
    pub consts: Vec<Const>,
}

#[derive(Debug, Clone)]
pub struct BcFunction {
    pub name: String,
    pub params: Vec<String>,
    pub chunk: Chunk,
    pub local_count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct BcProgram {
    pub functions: HashMap<String, BcFunction>,
}

struct Compiler<'a> {
    chunk: Chunk,
    locals: HashMap<String, u16>,
    local_count: usize,
    loop_stack: Vec<LoopCtx>,
    struct_names: &'a std::collections::HashSet<String>,
    methods: &'a HashMap<String, std::collections::HashSet<String>>, // Type -> method names
    _self_type: Option<String>,
}

struct LoopCtx {
    start: usize,
    break_jumps: Vec<usize>,
}

impl<'a> Compiler<'a> {
    fn new(params: &[Param], struct_names: &'a std::collections::HashSet<String>, methods: &'a HashMap<String, std::collections::HashSet<String>>, self_type: Option<String>) -> Self {
        let mut locals = HashMap::new();
        for p in params {
            let idx = locals.len() as u16;
            locals.insert(p.name.clone(), idx);
        }
        let local_count = locals.len();
        Self { chunk: Chunk::default(), locals, local_count, loop_stack: Vec::new(), struct_names, methods, _self_type: self_type }
    }

    fn emit(&mut self, op: Op) -> usize {
        let i = self.chunk.ops.len();
        self.chunk.ops.push(op);
        i
    }

    fn add_const(&mut self, c: Const) -> u16 {
        let i = self.chunk.consts.len();
        self.chunk.consts.push(c);
        i as u16
    }

    fn alloc_local(&mut self, name: &str) -> u16 {
        if let Some(&i) = self.locals.get(name) {
            return i;
        }
        let i = self.local_count as u16;
        self.local_count += 1;
        self.locals.insert(name.to_string(), i);
        i
    }

    fn compile_block(&mut self, block: &Block) -> Result<(), MoroError> {
        for s in &block.stmts { self.compile_stmt(s)?; }
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), MoroError> {
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.compile_expr(value)?;
                let idx = self.alloc_local(name);
                self.emit(Op::Store(idx));
            }
            Stmt::Assign { name, value, line, col } => {
                self.compile_expr(value)?;
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                self.emit(Op::Store(idx));
            }
            Stmt::Expr(e) => { self.compile_expr(e)?; self.emit(Op::Pop); }
            Stmt::Return { value, .. } => {
                if let Some(v) = value { self.compile_expr(v)?; } else { let c = self.add_const(Const::Unit); self.emit(Op::Const(c)); }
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
                self.loop_stack.push(LoopCtx { start, break_jumps: Vec::new() });
                self.compile_block(body)?;
                self.emit(Op::Jump(start));
                let end = self.chunk.ops.len();
                let ctx = self.loop_stack.pop().unwrap();
                self.patch(jf, end);
                for b in ctx.break_jumps { self.patch(b, end); }
            }
            Stmt::Break { .. } => {
                let j = self.emit(Op::Jump(usize::MAX));
                if let Some(ctx) = self.loop_stack.last_mut() { ctx.break_jumps.push(j); }
            }
            Stmt::Continue { .. } => {
                if let Some(ctx) = self.loop_stack.last() { let start = ctx.start; self.emit(Op::Jump(start)); }
            }
            Stmt::IndexAssign { target, index, value, line, col } => {
                self.compile_expr(target)?;
                self.compile_expr(index)?;
                self.compile_expr(value)?;
                self.emit(Op::IndexSet);
                if let Expr::Ident(name, _, _) = target {
                    let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                    self.emit(Op::Store(idx));
                } else {
                    self.emit(Op::Pop); // non-ident target not fully supported in MVP
                }
            }
            Stmt::FieldAssign { target, field, value, line, col } => {
                // compile target, value, then FieldSet, then store back to target if ident/self
                self.compile_expr(target)?;
                self.compile_expr(value)?;
                self.emit(Op::FieldSet(field.clone()));
                match target {
                    Expr::Ident(name, _, _) => {
                        let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                        self.emit(Op::Store(idx));
                    }
                    Expr::SelfVal(_, _) => {
                        let idx = *self.locals.get("self").ok_or_else(|| MoroError::runtime_at("self used outside method".to_string(), Span::new("", *line, *col)))?;
                        self.emit(Op::Store(idx));
                    }
                    _ => { self.emit(Op::Pop); }
                }
            }
            Stmt::Match { expr, arms, .. } => {
                self.compile_expr(expr)?;
                let tmp = self.alloc_local(&format!("__match_{}", self.local_count));
                self.emit(Op::Store(tmp));
                let mut end_jumps = Vec::new();
                for arm in arms {
                    let jf = self.compile_pattern_test(tmp, &arm.pattern)?;
                    // bind
                    self.compile_pattern_bind(tmp, &arm.pattern);
                    self.compile_block(&arm.body)?;
                    self.unbind_pattern(&arm.pattern);
                    end_jumps.push(self.emit(Op::Jump(usize::MAX)));
                    let next = self.chunk.ops.len();
                    self.patch(jf, next);
                }
                let end = self.chunk.ops.len();
                for j in end_jumps { self.patch(j, end); }
            }
        }
        Ok(())
    }

    fn patch(&mut self, idx: usize, target: usize) {
        match &mut self.chunk.ops[idx] {
            Op::Jump(t) | Op::JumpIfFalse(t) => *t = target,
            _ => {}
        }
    }

    fn compile_pattern_test(&mut self, tmp: u16, pat: &Pattern) -> Result<usize, MoroError> {
        match pat {
            Pattern::Wildcard(_, _) => {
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
        }
        Ok(self.emit(Op::JumpIfFalse(usize::MAX)))
    }

    fn compile_pattern_bind(&mut self, tmp: u16, pat: &Pattern) {
        let (name, unwrap) = match pat {
            Pattern::Some(n, _, _) => (Some(n.as_str()), "__unwrap_some"),
            Pattern::Ok(n, _, _) => (Some(n.as_str()), "__unwrap_ok"),
            Pattern::Err(n, _, _) => (Some(n.as_str()), "__unwrap_err"),
            _ => (None, ""),
        };
        if let Some(name) = name {
            self.emit(Op::Load(tmp));
            self.emit(Op::CallBuiltin { name: unwrap.into(), argc: 1 });
            let idx = self.alloc_local(name);
            self.emit(Op::Store(idx));
        }
    }

    fn unbind_pattern(&mut self, pat: &Pattern) {
        let name = match pat {
            Pattern::Some(n, _, _) | Pattern::Ok(n, _, _) | Pattern::Err(n, _, _) => Some(n.clone()),
            _ => None,
        };
        if let Some(n) = name { self.locals.remove(&n); }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<(), MoroError> {
        match expr {
            Expr::Int(v, _, _) => { let c = self.add_const(Const::I64(*v)); self.emit(Op::Const(c)); }
            Expr::Bool(v, _, _) => { let c = self.add_const(Const::Bool(*v)); self.emit(Op::Const(c)); }
            Expr::String(v, _, _) => { let c = self.add_const(Const::String(v.clone())); self.emit(Op::Const(c)); }
            Expr::Ident(name, line, col) => {
                let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                self.emit(Op::Load(idx));
            }
            Expr::Group(inner) => self.compile_expr(inner)?,
            Expr::Array { elements, .. } => {
                for e in elements { self.compile_expr(e)?; }
                self.emit(Op::MakeArray(elements.len() as u16));
            }
            Expr::Index { target, index, .. } => {
                self.compile_expr(target)?;
                self.compile_expr(index)?;
                self.emit(Op::IndexGet);
            }
            Expr::Unary { op, expr, .. } => {
                self.compile_expr(expr)?;
                match op { UnaryOp::Neg => self.emit(Op::Neg), UnaryOp::Not => self.emit(Op::Not) };
            }
            Expr::Binary { op, left, right, .. } => {
                self.compile_expr(left)?;
                self.compile_expr(right)?;
                let o = match op {
                    BinaryOp::Add => Op::Add, BinaryOp::Sub => Op::Sub, BinaryOp::Mul => Op::Mul, BinaryOp::Div => Op::Div,
                    BinaryOp::Eq => Op::Eq, BinaryOp::NotEq => Op::NotEq, BinaryOp::Lt => Op::Lt, BinaryOp::LtEq => Op::LtEq,
                    BinaryOp::Gt => Op::Gt, BinaryOp::GtEq => Op::GtEq,
                };
                self.emit(o);
            }
            Expr::SelfVal(line, col) => {
                let idx = *self.locals.get("self").ok_or_else(|| MoroError::runtime_at("self used outside method".to_string(), Span::new("", *line, *col)))?;
                self.emit(Op::Load(idx));
            }
            Expr::StructLit { name, fields, module, .. } => {
                if module.is_some() {
                    return Err(MoroError::runtime("bytecode VM MVP: module-qualified struct literal not supported yet".to_string()));
                }
                for (_, e) in fields { self.compile_expr(e)?; }
                let fnames = fields.iter().map(|(n,_)| n.clone()).collect::<Vec<_>>();
                self.emit(Op::MakeStruct { name: name.clone(), fields: fnames });
            }
            Expr::Field { target, field, .. } => {
                self.compile_expr(target)?;
                self.emit(Op::FieldGet(field.clone()));
            }
            Expr::MethodCall { target, method, args, .. } => {
                // Static/type method: Type.method(...)
                if let Expr::Ident(tname, _, _) = target.as_ref() {
                    if self.struct_names.contains(tname) && self.methods.get(tname).map(|m| m.contains(method)).unwrap_or(false) {
                        for a in args { self.compile_expr(a)?; }
                        self.emit(Op::Call { name: mangle_method(tname, method), argc: args.len() as u8 });
                        // done
                        return Ok(());
                    }
                }
                // Instance method: push target, then args; CallMethod pops args+target
                self.compile_expr(target)?;
                for a in args { self.compile_expr(a)?; }
                self.emit(Op::CallMethod { method: method.clone(), argc: args.len() as u8 });
            }
            Expr::Call { module: Some(_), .. } => {
                return Err(MoroError::runtime("bytecode VM MVP: module-qualified call not supported yet".to_string()));
            }
            Expr::Call { module: None, callee, args, .. } => {
                match callee.as_str() {
                    "print" => {
                        for a in args { self.compile_expr(a)?; }
                        self.emit(Op::Print(args.len() as u8));
                        let c = self.add_const(Const::Unit);
                        self.emit(Op::Const(c));
                    }
                    "len" | "clone" | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "Some" | "None" | "Ok" | "Err" => {
                        for a in args { self.compile_expr(a)?; }
                        self.emit(Op::CallBuiltin { name: callee.clone(), argc: args.len() as u8 });
                    }
                    "push" => {
                        if let Some(Expr::Ident(name, line, col)) = args.first() {
                            let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                            self.emit(Op::Load(idx));
                            self.compile_expr(&args[1])?;
                            self.emit(Op::CallBuiltin { name: "push".into(), argc: 2 });
                            self.emit(Op::Store(idx));
                            let c = self.add_const(Const::Unit);
                            self.emit(Op::Const(c));
                        } else {
                            return Err(MoroError::runtime("bytecode push MVP: first arg must be ident"));
                        }
                    }
                    "pop" => {
                        if args.len() != 1 {
                            return Err(MoroError::runtime("bytecode pop: expects 1 arg"));
                        }
                        if let Some(Expr::Ident(name, line, col)) = args.first() {
                            let idx = *self.locals.get(name).ok_or_else(|| MoroError::runtime_at(format!("undefined variable '{}'", name), Span::new("", *line, *col)))?;
                            self.emit(Op::ArrayPop(idx));
                        } else {
                            return Err(MoroError::runtime("bytecode pop MVP: first arg must be ident"));
                        }
                    }
                    _ => {
                        for a in args { self.compile_expr(a)?; }
                        self.emit(Op::Call { name: callee.clone(), argc: args.len() as u8 });
                    }
                }
            }
            Expr::Match { expr, arms, .. } => {
                self.compile_expr(expr)?;
                let tmp = self.alloc_local(&format!("__match_{}", self.local_count));
                self.emit(Op::Store(tmp));
                let mut end_jumps = Vec::new();
                for arm in arms {
                    let jf = self.compile_pattern_test(tmp, &arm.pattern)?;
                    self.compile_pattern_bind(tmp, &arm.pattern);
                    self.compile_expr(&arm.body)?;
                    self.unbind_pattern(&arm.pattern);
                    end_jumps.push(self.emit(Op::Jump(usize::MAX)));
                    let next = self.chunk.ops.len();
                    self.patch(jf, next);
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

pub fn compile_program(program: &Program) -> Result<BcProgram, MoroError> {
    let mut out = BcProgram::default();
    let mut struct_names = std::collections::HashSet::new();
    let mut methods: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    for s in &program.structs {
        struct_names.insert(s.name.clone());
        let entry = methods.entry(s.name.clone()).or_default();
        for m in &s.methods { entry.insert(m.name.clone()); }
    }
    for imp in &program.impls {
        struct_names.insert(imp.name.clone());
        let entry = methods.entry(imp.name.clone()).or_default();
        for m in &imp.methods { entry.insert(m.name.clone()); }
    }

    let compile_fn = |name: String, params: &[Param], body: &Block, self_type: Option<String>| -> Result<BcFunction, MoroError> {
        let mut c = Compiler::new(params, &struct_names, &methods, self_type);
        c.compile_block(body)?;
        let cidx = c.add_const(Const::Unit);
        c.emit(Op::Const(cidx));
        c.emit(Op::Ret);
        Ok(BcFunction { name: name.clone(), params: params.iter().map(|p| p.name.clone()).collect(), chunk: c.chunk, local_count: c.local_count })
    };

    for f in &program.functions {
        let bf = compile_fn(f.name.clone(), &f.params, &f.body, None)?;
        out.functions.insert(bf.name.clone(), bf);
    }
    for s in &program.structs {
        for m in &s.methods {
            let name = mangle_method(&s.name, &m.name);
            let bf = compile_fn(name, &m.params, &m.body, Some(s.name.clone()))?;
            out.functions.insert(bf.name.clone(), bf);
        }
    }
    for imp in &program.impls {
        for m in &imp.methods {
            let name = mangle_method(&imp.name, &m.name);
            let bf = compile_fn(name, &m.params, &m.body, Some(imp.name.clone()))?;
            out.functions.insert(bf.name.clone(), bf);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub enum Val {
    I64(i64),
    Bool(bool),
    String(String),
    Array(Vec<Val>),
    Struct { name: String, fields: Vec<(String, Val)> },
    OptionVal(Option<Box<Val>>),
    ResultVal(Result<Box<Val>, Box<Val>>),
    Unit,
}

impl Val {
    fn as_i64(&self) -> Result<i64, MoroError> { match self { Val::I64(v)=>Ok(*v), _=>Err(MoroError::runtime("expected i64")) } }
    fn as_bool(&self) -> Result<bool, MoroError> { match self { Val::Bool(v)=>Ok(*v), _=>Err(MoroError::runtime("expected bool")) } }
}

pub fn run_bc(program: &BcProgram) -> Result<(), MoroError> {
    let main = program.functions.get("main").ok_or_else(|| MoroError::runtime("missing main"))?;
    let mut vm = Vm { program };
    vm.call_fn(main, vec![])?;
    Ok(())
}

struct Vm<'a> { program: &'a BcProgram }

impl<'a> Vm<'a> {
    fn call_fn(&mut self, f: &BcFunction, args: Vec<Val>) -> Result<Val, MoroError> {
        let mut locals = vec![Val::Unit; f.local_count.max(args.len())];
        for (i,a) in args.into_iter().enumerate() { if i < locals.len() { locals[i]=a; } else { locals.push(a); } }
        let mut stack: Vec<Val> = Vec::new();
        let mut ip: usize = 0;
        let ops = &f.chunk.ops;
        while ip < ops.len() {
            let op = ops[ip].clone();
            ip += 1;
            match op {
                Op::Const(i) => stack.push(match &f.chunk.consts[i as usize] { Const::I64(v)=>Val::I64(*v), Const::Bool(v)=>Val::Bool(*v), Const::String(s)=>Val::String(s.clone()), Const::Unit=>Val::Unit }),
                Op::Pop => { stack.pop(); }
                Op::Load(i) => stack.push(locals.get(i as usize).cloned().unwrap_or(Val::Unit)),
                Op::Store(i) => { let v=stack.pop().unwrap_or(Val::Unit); let idx=i as usize; if idx>=locals.len(){locals.resize(idx+1,Val::Unit);} locals[idx]=v; }
                Op::DefLocal(_) => {}
                Op::Add => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::I64(a+b)); }
                Op::Sub => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::I64(a-b)); }
                Op::Mul => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::I64(a*b)); }
                Op::Div => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; if b==0 {return Err(MoroError::runtime("division by zero"));} stack.push(Val::I64(a/b)); }
                Op::Eq => { let b=stack.pop().unwrap(); let a=stack.pop().unwrap(); stack.push(Val::Bool(eq_val(&a,&b))); }
                Op::NotEq => { let b=stack.pop().unwrap(); let a=stack.pop().unwrap(); stack.push(Val::Bool(!eq_val(&a,&b))); }
                Op::Lt => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::Bool(a<b)); }
                Op::LtEq => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::Bool(a<=b)); }
                Op::Gt => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::Bool(a>b)); }
                Op::GtEq => { let b=stack.pop().unwrap().as_i64()?; let a=stack.pop().unwrap().as_i64()?; stack.push(Val::Bool(a>=b)); }
                Op::Neg => { let a=stack.pop().unwrap().as_i64()?; stack.push(Val::I64(-a)); }
                Op::Not => { let a=stack.pop().unwrap().as_bool()?; stack.push(Val::Bool(!a)); }
                Op::Jump(t) => { ip = t; }
                Op::JumpIfFalse(t) => { let c=stack.pop().unwrap().as_bool()?; if !c { ip=t; } }
                Op::Call { name, argc } => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(stack.pop().unwrap()); } args.reverse();
                    let callee = self.program.functions.get(&name).ok_or_else(|| MoroError::runtime(format!("unknown function '{}'", name)))?;
                    let r = self.call_fn(callee, args)?;
                    stack.push(r);
                }
                Op::CallBuiltin { name, argc } => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(stack.pop().unwrap()); } args.reverse();
                    let r = match name.as_str() {
                        "len" => match &args[0] { Val::Array(a)=>Val::I64(a.len() as i64), Val::String(s)=>Val::I64(s.chars().count() as i64), _=>return Err(MoroError::runtime("len bad arg")) },
                        "clone" => args[0].clone(),
                        "Some" => Val::OptionVal(Some(Box::new(args[0].clone()))),
                        "None" => Val::OptionVal(None),
                        "Ok" => Val::ResultVal(Ok(Box::new(args[0].clone()))),
                        "Err" => Val::ResultVal(Err(Box::new(args[0].clone()))),
                        "is_some" => match &args[0] { Val::OptionVal(Some(_))=>Val::Bool(true), Val::OptionVal(None)=>Val::Bool(false), _=>return Err(MoroError::runtime("is_some expects Option")) },
                        "is_none" => match &args[0] { Val::OptionVal(None)=>Val::Bool(true), Val::OptionVal(Some(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_none expects Option")) },
                        "is_ok" => match &args[0] { Val::ResultVal(Ok(_))=>Val::Bool(true), Val::ResultVal(Err(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_ok expects Result")) },
                        "is_err" => match &args[0] { Val::ResultVal(Err(_))=>Val::Bool(true), Val::ResultVal(Ok(_))=>Val::Bool(false), _=>return Err(MoroError::runtime("is_err expects Result")) },
                        "unwrap_or" => match &args[0] { Val::OptionVal(Some(v))=>*v.clone(), Val::OptionVal(None)=>args[1].clone(), _=>return Err(MoroError::runtime("unwrap_or expects Option")) },
                        "__unwrap_some" => match &args[0] { Val::OptionVal(Some(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_some failed")) },
                        "__unwrap_ok" => match &args[0] { Val::ResultVal(Ok(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_ok failed")) },
                        "__unwrap_err" => match &args[0] { Val::ResultVal(Err(v))=>*v.clone(), _=>return Err(MoroError::runtime("pattern unwrap_err failed")) },
                        "push" => match &args[0] { Val::Array(a)=>{ let mut na=a.clone(); na.push(args[1].clone()); Val::Array(na) }, _=>return Err(MoroError::runtime("push expects array")) },
                        _ => return Err(MoroError::runtime(format!("unknown builtin '{}'", name))),
                    };
                    stack.push(r);
                }
                Op::Print(argc) => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(stack.pop().unwrap()); } args.reverse();
                    let s = args.iter().map(fmt_val).collect::<Vec<_>>().join(" ");
                    println!("{}", s);
                }
                Op::MakeArray(n) => { let mut items=Vec::new(); for _ in 0..n { items.push(stack.pop().unwrap()); } items.reverse(); stack.push(Val::Array(items)); }
                Op::IndexGet => {
                    let idx = stack.pop().unwrap().as_i64()?; let target = stack.pop().unwrap();
                    match target { Val::Array(a)=>{ let i=idx as usize; let v=a.get(i).cloned().ok_or_else(|| MoroError::runtime("index out of bounds"))?; stack.push(v); }, _=>return Err(MoroError::runtime("index on non-array")) }
                }
                Op::IndexSet => {
                    let val=stack.pop().unwrap(); let idx=stack.pop().unwrap().as_i64()?; let target=stack.pop().unwrap();
                    match target { Val::Array(mut a)=>{ let i=idx as usize; if i>=a.len(){return Err(MoroError::runtime("index out of bounds"));} a[i]=val; stack.push(Val::Array(a)); }, _=>return Err(MoroError::runtime("index set on non-array")) }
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
                    for _ in 0..fields.len() { vals.push(stack.pop().unwrap()); }
                    vals.reverse();
                    let mut sf = Vec::new();
                    for (k, v) in fields.iter().zip(vals.into_iter()) { sf.push((k.clone(), v)); }
                    stack.push(Val::Struct { name, fields: sf });
                }
                Op::FieldGet(field) => {
                    let target = stack.pop().unwrap();
                    match target {
                        Val::Struct { fields, .. } => {
                            let v = fields.iter().find(|(k,_)| k==&field).map(|(_,v)| v.clone()).ok_or_else(|| MoroError::runtime(format!("unknown field '{}'", field)))?;
                            stack.push(v);
                        }
                        _ => return Err(MoroError::runtime("field get on non-struct")),
                    }
                }
                Op::FieldSet(field) => {
                    let val = stack.pop().unwrap();
                    let target = stack.pop().unwrap();
                    match target {
                        Val::Struct { name, mut fields } => {
                            let mut found = false;
                            for (k,v) in fields.iter_mut() { if k==&field { *v = val.clone(); found = true; break; } }
                            if !found { return Err(MoroError::runtime(format!("unknown field '{}'", field))); }
                            stack.push(Val::Struct { name, fields });
                        }
                        _ => return Err(MoroError::runtime("field set on non-struct")),
                    }
                }
                Op::CallMethod { method, argc } => {
                    let mut args = Vec::new(); for _ in 0..argc { args.push(stack.pop().unwrap()); } args.reverse();
                    let target = stack.pop().unwrap();
                    let type_name = match &target { Val::Struct { name, .. } => name.clone(), _ => return Err(MoroError::runtime("method call on non-struct")) };
                    let fname = mangle_method(&type_name, &method);
                    let callee = self.program.functions.get(&fname).ok_or_else(|| MoroError::runtime(format!("unknown method '{}.{}'", type_name, method)))?;
                    let mut call_args = Vec::with_capacity(1 + args.len());
                    call_args.push(target);
                    call_args.extend(args);
                    let r = self.call_fn(callee, call_args)?;
                    stack.push(r);
                }
                Op::Len => {}
                Op::Ret => { return Ok(stack.pop().unwrap_or(Val::Unit)); }
                Op::Halt => break,
            }
        }
        Ok(Val::Unit)
    }
}

fn eq_val(a: &Val, b: &Val) -> bool {
    match (a,b) {
        (Val::I64(a),Val::I64(b))=>a==b,
        (Val::Bool(a),Val::Bool(b))=>a==b,
        (Val::String(a),Val::String(b))=>a==b,
        (Val::Unit,Val::Unit)=>true,
        (Val::OptionVal(a), Val::OptionVal(b)) => match (a,b) { (None,None)=>true, (Some(a),Some(b))=>eq_val(a,b), _=>false },
        (Val::ResultVal(a), Val::ResultVal(b)) => match (a,b) { (Ok(a),Ok(b))=>eq_val(a,b), (Err(a),Err(b))=>eq_val(a,b), _=>false },
        (Val::Array(a), Val::Array(b)) => a.len()==b.len() && a.iter().zip(b).all(|(x,y)| eq_val(x,y)),
        (Val::Struct { name: na, fields: fa }, Val::Struct { name: nb, fields: fb }) => {
            na == nb && fa.len() == fb.len() && fa.iter().zip(fb).all(|((ka,va),(kb,vb))| ka==kb && eq_val(va,vb))
        }
        _=>false,
    }
}

fn fmt_val(v: &Val) -> String {
    match v {
        Val::I64(n)=>n.to_string(),
        Val::Bool(b)=>b.to_string(),
        Val::String(s)=>s.clone(),
        Val::Array(a)=>format!("[{}]", a.iter().map(fmt_val).collect::<Vec<_>>().join(", ")),
        Val::Struct { name, fields } => {
            let inner = fields.iter().map(|(k,v)| format!("{}: {}", k, fmt_val(v))).collect::<Vec<_>>().join(", ");
            format!("{} {{ {} }}", name, inner)
        }
        Val::OptionVal(Some(v))=>format!("Some({})", fmt_val(v)),
        Val::OptionVal(None)=>"None".to_string(),
        Val::ResultVal(Ok(v))=>format!("Ok({})", fmt_val(v)),
        Val::ResultVal(Err(v))=>format!("Err({})", fmt_val(v)),
        Val::Unit=>"()".to_string(),
    }
}
