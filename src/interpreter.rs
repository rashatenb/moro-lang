use std::collections::HashMap;

use crate::ast::*;
use crate::error::MoroError;

#[derive(Debug, Clone)]
pub enum Value {
    I32(i32),
    I64(i64),
    Bool(bool),
    String(String),
    Unit,
}

impl Value {
    fn is_copy(&self) -> bool {
        matches!(self, Value::I32(_) | Value::I64(_) | Value::Bool(_) | Value::Unit)
    }

    fn type_name(&self) -> &'static str {
        match self {
            Value::I32(_) => "i32",
            Value::I64(_) => "i64",
            Value::Bool(_) => "bool",
            Value::String(_) => "string",
            Value::Unit => "()",
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::I32(n) => write!(f, "{}", n),
            Value::I64(n) => write!(f, "{}", n),
            Value::Bool(b) => write!(f, "{}", b),
            Value::String(s) => write!(f, "{}", s),
            Value::Unit => write!(f, "()"),
        }
    }
}

#[derive(Debug, Clone)]
struct Binding {
    value: Option<Value>, // None = moved
    mutable: bool,
    ty: Option<TypeName>,
}

struct Env {
    scopes: Vec<HashMap<String, Binding>>,
}

impl Env {
    fn new() -> Self {
        Self { scopes: vec![HashMap::new()] }
    }
    fn push(&mut self) { self.scopes.push(HashMap::new()); }
    fn pop(&mut self) { self.scopes.pop(); }

    fn define(&mut self, name: String, value: Value, mutable: bool, ty: Option<TypeName>) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, Binding { value: Some(value), mutable, ty });
        }
    }

    fn get(&mut self, name: &str) -> Result<Value, MoroError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.get_mut(name) {
                if let Some(v) = &b.value {
                    if v.is_copy() {
                        return Ok(v.clone());
                    } else {
                        // move
                        let moved = b.value.take().unwrap();
                        return Ok(moved);
                    }
                } else {
                    return Err(MoroError::runtime(format!("use of moved value '{}'", name)));
                }
            }
        }
        Err(MoroError::runtime(format!("undefined variable '{}'", name)))
    }

    fn assign(&mut self, name: &str, value: Value) -> Result<(), MoroError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.get_mut(name) {
                if !b.mutable {
                    return Err(MoroError::runtime(format!("cannot assign to immutable variable '{}'", name)));
                }
                b.value = Some(value);
                return Ok(());
            }
        }
        Err(MoroError::runtime(format!("undefined variable '{}'", name)))
    }
}

pub fn run(program: &Program) -> Result<(), MoroError> {
    let mut interp = Interpreter {
        functions: program.functions.iter().cloned().map(|f| (f.name.clone(), f)).collect(),
    };
    interp.call_function("main", vec![])?;
    Ok(())
}

struct Interpreter {
    functions: HashMap<String, Function>,
}

enum Flow {
    Next,
    Return(Value),
    Break,
    ContinueLoop,
}

impl Interpreter {
    fn call_function(&mut self, name: &str, args: Vec<Value>) -> Result<Value, MoroError> {
        if name == "print" {
            for (i, a) in args.iter().enumerate() {
                if i > 0 { print!(" "); }
                print!("{}", a);
            }
            println!();
            return Ok(Value::Unit);
        }

        let func = self.functions.get(name).cloned()
            .ok_or_else(|| MoroError::runtime(format!("undefined function '{}'", name)))?;

        if func.params.len() != args.len() {
            return Err(MoroError::runtime(format!(
                "function '{}' expects {} args, got {}",
                name, func.params.len(), args.len()
            )));
        }

        let mut env = Env::new();
        for (p, a) in func.params.iter().zip(args.into_iter()) {
            let val = coerce_to_type(a, &p.ty)?;
            env.define(p.name.clone(), val, false, Some(p.ty.clone()));
        }

        match self.exec_block(&func.body, &mut env)? {
            Flow::Return(v) => {
                if let Some(rt) = &func.return_type {
                    coerce_to_type(v, rt)
                } else {
                    Ok(v)
                }
            }
            Flow::Next => {
                if func.return_type.is_none() || matches!(func.return_type, Some(TypeName::Unit)) {
                    Ok(Value::Unit)
                } else {
                    Err(MoroError::runtime(format!("function '{}' did not return a value", name)))
                }
            }
            Flow::Break | Flow::ContinueLoop => Err(MoroError::runtime("break/continue outside of loop")),
        }
    }

    fn exec_block(&mut self, block: &Block, env: &mut Env) -> Result<Flow, MoroError> {
        env.push();
        for stmt in &block.stmts {
            match self.exec_stmt(stmt, env)? {
                Flow::Next => {}
                f @ Flow::Return(_) | f @ Flow::Break | f @ Flow::ContinueLoop => { env.pop(); return Ok(f); }
            }
        }
        env.pop();
        Ok(Flow::Next)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> Result<Flow, MoroError> {
        match stmt {
            Stmt::Let { name, mutable, ty, value, .. } => {
                let mut v = self.eval_expr(value, env)?;
                if let Some(t) = ty {
                    v = coerce_to_type(v, t)?;
                }
                env.define(name.clone(), v, *mutable, ty.clone());
                Ok(Flow::Next)
            }
            Stmt::Assign { name, value, .. } => {
                let v = self.eval_expr(value, env)?;
                env.assign(name, v)?;
                Ok(Flow::Next)
            }
            Stmt::Expr(e) => {
                self.eval_expr(e, env)?;
                Ok(Flow::Next)
            }
            Stmt::Break { .. } => Ok(Flow::Break),
            Stmt::Continue { .. } => Ok(Flow::ContinueLoop),
            Stmt::Return { value, .. } => {
                let v = match value {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::Unit,
                };
                Ok(Flow::Return(v))
            }
            Stmt::If { cond, then_block, else_block, .. } => {
                let c = self.eval_expr(cond, env)?;
                match c {
                    Value::Bool(true) => self.exec_block(then_block, env),
                    Value::Bool(false) => {
                        if let Some(eb) = else_block { self.exec_block(eb, env) } else { Ok(Flow::Next) }
                    }
                    other => Err(MoroError::runtime(format!("if condition must be bool, got {}", other.type_name()))),
                }
            }
            Stmt::While { cond, body, .. } => {
                loop {
                    let c = self.eval_expr(cond, env)?;
                    match c {
                        Value::Bool(true) => {
                            match self.exec_block(body, env)? {
                                Flow::Next => {}
                                Flow::Return(v) => return Ok(Flow::Return(v)),
                                Flow::Break => break,
                                Flow::ContinueLoop => continue,
                            }
                        }
                        Value::Bool(false) => break,
                        other => return Err(MoroError::runtime(format!("while condition must be bool, got {}", other.type_name()))),
                    }
                }
                Ok(Flow::Next)
            }
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &mut Env) -> Result<Value, MoroError> {
        match expr {
            Expr::Int(n, _, _) => Ok(Value::I64(*n)),
            Expr::Bool(b, _, _) => Ok(Value::Bool(*b)),
            Expr::String(s, _, _) => Ok(Value::String(s.clone())),
            Expr::Ident(name, _, _) => env.get(name),
            Expr::Group(e) => self.eval_expr(e, env),
            Expr::Unary { op, expr, .. } => {
                let v = self.eval_expr(expr, env)?;
                match (op, v) {
                    (UnaryOp::Neg, Value::I64(n)) => Ok(Value::I64(-n)),
                    (UnaryOp::Neg, Value::I32(n)) => Ok(Value::I32(-n)),
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (op, v) => Err(MoroError::runtime(format!("invalid unary op {:?} for {}", op, v.type_name()))),
                }
            }
            Expr::Binary { op, left, right, .. } => {
                let l = self.eval_expr(left, env)?;
                let r = self.eval_expr(right, env)?;
                eval_binary(*op, l, r)
            }
            Expr::Call { callee, args, .. } => {
                let mut vals = Vec::new();
                for a in args { vals.push(self.eval_expr(a, env)?); }
                self.call_function(callee, vals)
            }
        }
    }
}

fn coerce_to_type(v: Value, ty: &TypeName) -> Result<Value, MoroError> {
    match (ty, v) {
        (TypeName::I32, Value::I64(n)) => i32::try_from(n).map(Value::I32).map_err(|_| MoroError::runtime("i32 out of range")),
        (TypeName::I32, Value::I32(n)) => Ok(Value::I32(n)),
        (TypeName::I64, Value::I64(n)) => Ok(Value::I64(n)),
        (TypeName::I64, Value::I32(n)) => Ok(Value::I64(n as i64)),
        (TypeName::Bool, Value::Bool(b)) => Ok(Value::Bool(b)),
        (TypeName::String, Value::String(s)) => Ok(Value::String(s)),
        (TypeName::Unit, Value::Unit) => Ok(Value::Unit),
        (ty, v) => Err(MoroError::runtime(format!("type mismatch: expected {:?}, got {}", ty, v.type_name()))),
    }
}

fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::I64(n) => Some(*n),
        Value::I32(n) => Some(*n as i64),
        _ => None,
    }
}

fn eval_binary(op: BinaryOp, l: Value, r: Value) -> Result<Value, MoroError> {
    match op {
        BinaryOp::Add => {
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a + b)); }
            match (l, r) {
                (Value::String(a), Value::String(b)) => Ok(Value::String(a + &b)),
                (a, b) => Err(MoroError::runtime(format!("invalid + for {} and {}", a.type_name(), b.type_name()))),
            }
        }
        BinaryOp::Sub => {
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a - b)); }
            Err(MoroError::runtime(format!("invalid - for {} and {}", l.type_name(), r.type_name())))
        }
        BinaryOp::Mul => {
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a * b)); }
            Err(MoroError::runtime(format!("invalid * for {} and {}", l.type_name(), r.type_name())))
        }
        BinaryOp::Div => {
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) {
                if b == 0 { return Err(MoroError::runtime("division by zero")); }
                return Ok(Value::I64(a / b));
            }
            Err(MoroError::runtime(format!("invalid / for {} and {}", l.type_name(), r.type_name())))
        }
        BinaryOp::Eq => Ok(Value::Bool(eq_val(&l, &r)?)),
        BinaryOp::NotEq => Ok(Value::Bool(!eq_val(&l, &r)?)),
        BinaryOp::Lt => cmp_val(&l, &r, |o| o.is_lt()),
        BinaryOp::LtEq => cmp_val(&l, &r, |o| o.is_le()),
        BinaryOp::Gt => cmp_val(&l, &r, |o| o.is_gt()),
        BinaryOp::GtEq => cmp_val(&l, &r, |o| o.is_ge()),
    }
}

fn eq_val(l: &Value, r: &Value) -> Result<bool, MoroError> {
    if let (Some(a), Some(b)) = (as_i64(l), as_i64(r)) { return Ok(a == b); }
    match (l, r) {
        (Value::Bool(a), Value::Bool(b)) => Ok(a == b),
        (Value::String(a), Value::String(b)) => Ok(a == b),
        (Value::Unit, Value::Unit) => Ok(true),
        (a, b) => Err(MoroError::runtime(format!("cannot compare {} and {}", a.type_name(), b.type_name()))),
    }
}

fn cmp_val(l: &Value, r: &Value, f: impl Fn(std::cmp::Ordering) -> bool) -> Result<Value, MoroError> {
    if let (Some(a), Some(b)) = (as_i64(l), as_i64(r)) { return Ok(Value::Bool(f(a.cmp(&b)))); }
    match (l, r) {
        (Value::String(a), Value::String(b)) => Ok(Value::Bool(f(a.cmp(b)))),
        (a, b) => Err(MoroError::runtime(format!("cannot order {} and {}", a.type_name(), b.type_name()))),
    }
}
