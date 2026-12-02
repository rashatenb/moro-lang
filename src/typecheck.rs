use std::collections::HashMap;

use crate::ast::*;
use crate::error::{MoroError, Span};

#[derive(Debug, Clone, PartialEq)]
enum Ty {
    I32,
    I64,
    Bool,
    String,
    Unit,
    Array(Box<Ty>),
    Struct(String),
}

fn from_type_name(t: &TypeName) -> Ty {
    match t {
        TypeName::I32 => Ty::I32,
        TypeName::I64 => Ty::I64,
        TypeName::Bool => Ty::Bool,
        TypeName::String => Ty::String,
        TypeName::Unit => Ty::Unit,
        TypeName::Array(inner) => Ty::Array(Box::new(from_type_name(inner))),
        TypeName::Named(name) => Ty::Struct(name.clone()),
    }
}

fn ty_name(t: &Ty) -> String {
    match t {
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::Bool => "bool".into(),
        Ty::String => "string".into(),
        Ty::Unit => "()".into(),
        Ty::Array(inner) => format!("[{}]", ty_name(inner)),
        Ty::Struct(name) => name.clone(),
    }
}

fn is_copy(t: &Ty) -> bool {
    matches!(t, Ty::I32 | Ty::I64 | Ty::Bool | Ty::Unit)
}

struct FnSig {
    params: Vec<Ty>,
    ret: Ty,
}

pub fn check(program: &Program, path: &str) -> Result<(), MoroError> {
    let mut structs: HashMap<String, Vec<(String, Ty)>> = HashMap::new();
    for s in &program.structs {
        if structs.contains_key(&s.name) {
            return Err(MoroError::type_err(format!("duplicate struct '{}'", s.name), Some(Span::new(path, s.line, s.col))));
        }
        let mut fields = Vec::new();
        let mut seen = HashMap::new();
        for f in &s.fields {
            if seen.insert(f.name.clone(), true).is_some() {
                return Err(MoroError::type_err(format!("duplicate field '{}' in struct '{}'", f.name, s.name), Some(Span::new(path, s.line, s.col))));
            }
            fields.push((f.name.clone(), from_type_name(&f.ty)));
        }
        structs.insert(s.name.clone(), fields);
    }

    let mut funcs: HashMap<String, FnSig> = HashMap::new();
    funcs.insert("print".into(), FnSig { params: vec![], ret: Ty::Unit }); // variadic-like handled specially

    for f in &program.functions {
        let params = f.params.iter().map(|p| from_type_name(&p.ty)).collect::<Vec<_>>();
        let ret = f.return_type.as_ref().map(from_type_name).unwrap_or(Ty::Unit);
        funcs.insert(f.name.clone(), FnSig { params, ret });
    }

    if !funcs.contains_key("main") {
        return Err(MoroError::type_err("missing 'main' function", Some(Span::new(path, 1, 1))));
    }

    for f in &program.functions {
        check_function(f, &funcs, &structs, path)?;
    }
    Ok(())
}

struct Env {
    scopes: Vec<HashMap<String, (Ty, bool, bool)>>, // type, mutable, moved
}

impl Env {
    fn new() -> Self { Self { scopes: vec![HashMap::new()] } }
    fn push(&mut self) { self.scopes.push(HashMap::new()); }
    fn pop(&mut self) { self.scopes.pop(); }
    fn define(&mut self, name: String, ty: Ty, mutable: bool) {
        self.scopes.last_mut().unwrap().insert(name, (ty, mutable, false));
    }
    fn lookup(&self, name: &str) -> Option<(Ty, bool, bool)> {
        for s in self.scopes.iter().rev() {
            if let Some((ty, mutable, moved)) = s.get(name) {
                return Some((ty.clone(), *mutable, *moved));
            }
        }
        None
    }
    fn use_var(&mut self, name: &str) -> Option<(Ty, bool, bool)> {
        for s in self.scopes.iter_mut().rev() {
            if let Some(v) = s.get_mut(name) {
                let (ty, mutable, moved) = (v.0.clone(), v.1, v.2);
                if moved {
                    return Some((ty, mutable, true));
                }
                if !is_copy(&ty) {
                    v.2 = true;
                }
                return Some((ty, mutable, false));
            }
        }
        None
    }
    fn assign_clear_moved(&mut self, name: &str) -> Result<(), ()> {
        for s in self.scopes.iter_mut().rev() {
            if let Some(v) = s.get_mut(name) {
                v.2 = false;
                return Ok(());
            }
        }
        Err(())
    }

    fn snapshot(&self) -> Vec<HashMap<String, (Ty, bool, bool)>> {
        self.scopes.clone()
    }

    fn restore(&mut self, snap: Vec<HashMap<String, (Ty, bool, bool)>>) {
        self.scopes = snap;
    }

    fn merge_moved_from(&mut self, other: &Vec<HashMap<String, (Ty, bool, bool)>>) {
        // mark moved if moved in either self or other
        for (i, scope) in self.scopes.iter_mut().enumerate() {
            if let Some(os) = other.get(i) {
                for (k, v) in scope.iter_mut() {
                    if let Some(ov) = os.get(k) {
                        if ov.2 { v.2 = true; }
                    }
                }
            }
        }
    }
}

fn check_function(f: &Function, funcs: &HashMap<String, FnSig>, structs: &HashMap<String, Vec<(String, Ty)>>, path: &str) -> Result<(), MoroError> {
    let mut env = Env::new();
    for p in &f.params {
        env.define(p.name.clone(), from_type_name(&p.ty), false);
    }
    let ret = f.return_type.as_ref().map(from_type_name).unwrap_or(Ty::Unit);
    let saw_return = check_block(&f.body, &mut env, funcs, structs, &ret, path, 0)?;
    if ret != Ty::Unit && !saw_return {
        return Err(MoroError::type_err(
            format!("function '{}' may not return a value on all paths", f.name),
            Some(Span::new(path, f.line, f.col)),
        ));
    }
    Ok(())
}

fn check_block(block: &Block, env: &mut Env, funcs: &HashMap<String, FnSig>, structs: &HashMap<String, Vec<(String, Ty)>>, ret: &Ty, path: &str, loop_depth: usize) -> Result<bool, MoroError> {
    env.push();
    let mut always_returns = false;
    for stmt in &block.stmts {
        let r = check_stmt(stmt, env, funcs, structs, ret, path, loop_depth)?;
        if r { always_returns = true; }
    }
    env.pop();
    Ok(always_returns)
}

fn check_stmt(stmt: &Stmt, env: &mut Env, funcs: &HashMap<String, FnSig>, structs: &HashMap<String, Vec<(String, Ty)>>, ret: &Ty, path: &str, loop_depth: usize) -> Result<bool, MoroError> {
    match stmt {
        Stmt::Let { name, mutable, ty, value, line, col } => {
            let decl_ty = ty.as_ref().map(from_type_name);
            let vt = match (value, &decl_ty) {
                (Expr::Array { elements, .. }, Some(Ty::Array(inner))) if elements.is_empty() => Ty::Array(inner.clone()),
                _ => infer_expr(value, env, funcs, structs, path)?,
            };
            let final_ty = if let Some(decl) = decl_ty {
                if !assignable(&vt, &decl) {
                    return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&decl), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
                decl
            } else {
                vt
            };
            env.define(name.clone(), final_ty, *mutable);
            Ok(false)
        }
        Stmt::Assign { name, value, line, col } => {
            let (vt, mutable, _moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *line, *col))))?;
            if !mutable {
                return Err(MoroError::type_err(format!("cannot assign to immutable variable '{}'", name), Some(Span::new(path, *line, *col))));
            }
            let et = infer_expr(value, env, funcs, structs, path)?;
            if !assignable(&et, &vt) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&vt), ty_name(&et)), Some(Span::new(path, *line, *col))));
            }
            let _ = env.assign_clear_moved(name);
            Ok(false)
        }
        Stmt::IndexAssign { target, index, value, line, col } => {
            let it = infer_expr(index, env, funcs, structs, path)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be integer, got {}", ty_name(&it)), Some(Span::new(path, *line, *col))));
            }
            let tt = match target {
                Expr::Ident(name, l2, c2) => {
                    let (t, mutable, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    if !mutable { return Err(MoroError::type_err(format!("cannot assign to immutable variable '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                _ => infer_expr(target, env, funcs, structs, path)?,
            };
            let elem_ty = match tt {
                Ty::Array(inner) => *inner,
                other => return Err(MoroError::type_err(format!("cannot index into {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let vt = infer_expr(value, env, funcs, structs, path)?;
            if !assignable(&vt, &elem_ty) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
        Stmt::FieldAssign { target, field, value, line, col } => {
            let tt = match target {
                Expr::Ident(name, l2, c2) => {
                    let (t, mutable, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    if !mutable { return Err(MoroError::type_err(format!("cannot assign to immutable variable '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                _ => return Err(MoroError::type_err("field assignment target must be a mutable variable for now", Some(Span::new(path, *line, *col)))),
            };
            let sname = match tt {
                Ty::Struct(n) => n,
                other => return Err(MoroError::type_err(format!("cannot access field on {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let fields = structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}'", sname, field), Some(Span::new(path, *line, *col))))?;
            let vt = infer_expr(value, env, funcs, structs, path)?;
            if !assignable(&vt, &ft) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&ft), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
        Stmt::Expr(e) => { infer_expr(e, env, funcs, structs, path)?; Ok(false) }
        Stmt::Return { value, line, col } => {
            let vt = match value { Some(e) => infer_expr(e, env, funcs, structs, path)?, None => Ty::Unit };
            if !assignable(&vt, ret) {
                return Err(MoroError::type_err(format!("return type mismatch: expected {}, got {}", ty_name(ret), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(true)
        }
        Stmt::If { cond, then_block, else_block, line, col } => {
            let ct = infer_expr(cond, env, funcs, structs, path)?;
            if ct != Ty::Bool {
                return Err(MoroError::type_err(format!("if condition must be bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col))));
            }
            let snap_cond = env.snapshot();
            let tr = check_block(then_block, env, funcs, structs, ret, path, loop_depth)?;
            let snap_then = env.snapshot();
            env.restore(snap_cond.clone());
            let (er, snap_else) = if let Some(eb) = else_block {
                let er = check_block(eb, env, funcs, structs, ret, path, loop_depth)?;
                (er, env.snapshot())
            } else {
                (false, snap_cond.clone())
            };
            env.restore(snap_cond);
            env.merge_moved_from(&snap_then);
            env.merge_moved_from(&snap_else);
            Ok(tr && er)
        }
        Stmt::While { cond, body, line, col } => {
            let ct = infer_expr(cond, env, funcs, structs, path)?;
            if ct != Ty::Bool {
                return Err(MoroError::type_err(format!("while condition must be bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col))));
            }
            let snap_cond = env.snapshot();
            check_block(body, env, funcs, structs, ret, path, loop_depth + 1)?;
            let snap_body = env.snapshot();
            env.restore(snap_cond);
            env.merge_moved_from(&snap_body);
            Ok(false) // may not execute
        }
        Stmt::Break { line, col } => {
            if loop_depth == 0 {
                return Err(MoroError::type_err("break outside of loop", Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
        Stmt::Continue { line, col } => {
            if loop_depth == 0 {
                return Err(MoroError::type_err("continue outside of loop", Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
    }
}

fn assignable(from: &Ty, to: &Ty) -> bool {
    if from == to { return true; }
    match (from, to) {
        (Ty::I64, Ty::I32) | (Ty::I32, Ty::I64) => true,
        (Ty::Array(a), Ty::Array(b)) => assignable(a, b),
        _ => false,
    }
}

fn infer_expr(expr: &Expr, env: &mut Env, funcs: &HashMap<String, FnSig>, structs: &HashMap<String, Vec<(String, Ty)>>, path: &str) -> Result<Ty, MoroError> {
    match expr {
        Expr::Int(_, _, _) => Ok(Ty::I64),
        Expr::Bool(_, _, _) => Ok(Ty::Bool),
        Expr::String(_, _, _) => Ok(Ty::String),
        Expr::Ident(name, line, col) => {
            let (t, _, moved) = env.use_var(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *line, *col))))?;
            if moved {
                return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *line, *col))));
            }
            Ok(t)
        }
        Expr::Group(e) => infer_expr(e, env, funcs, structs, path),
        Expr::Array { elements, line, col } => {
            if elements.is_empty() {
                return Err(MoroError::type_err("cannot infer type of empty array; add a type annotation", Some(Span::new(path, *line, *col))));
            }
            let mut elem_ty = infer_expr(&elements[0], env, funcs, structs, path)?;
            for e in elements.iter().skip(1) {
                let et = infer_expr(e, env, funcs, structs, path)?;
                if !assignable(&et, &elem_ty) && assignable(&elem_ty, &et) {
                    elem_ty = et;
                } else if !assignable(&et, &elem_ty) {
                    return Err(MoroError::type_err(format!("array element type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&et)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Array(Box::new(elem_ty)))
        }
        Expr::Index { target, index, line, col } => {
            let it = infer_expr(index, env, funcs, structs, path)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be integer, got {}", ty_name(&it)), Some(Span::new(path, *line, *col))));
            }
            let tt = match target.as_ref() {
                Expr::Ident(name, l2, c2) => {
                    let (t, _, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                _ => infer_expr(target, env, funcs, structs, path)?,
            };
            match tt {
                Ty::Array(inner) => Ok(*inner),
                other => Err(MoroError::type_err(format!("cannot index into {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::Field { target, field, line, col } => {
            let tt = match target.as_ref() {
                Expr::Ident(name, l2, c2) => {
                    let (t, _, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                _ => infer_expr(target, env, funcs, structs, path)?,
            };
            let sname = match tt {
                Ty::Struct(n) => n,
                other => return Err(MoroError::type_err(format!("cannot access field on {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let fields = structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}'", sname, field), Some(Span::new(path, *line, *col))))?;
            if !is_copy(&ft) {
                return Err(MoroError::type_err(format!("cannot move non-copy field '{}' out of struct; copy/clone not supported yet", field), Some(Span::new(path, *line, *col))));
            }
            Ok(ft)
        }
        Expr::StructLit { name, fields, line, col } => {
            let def = structs.get(name).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", name), Some(Span::new(path, *line, *col))))?.clone();
            let mut seen = HashMap::new();
            for (fname, fval) in fields {
                if seen.insert(fname.clone(), true).is_some() {
                    return Err(MoroError::type_err(format!("duplicate field '{}' in struct literal", fname), Some(Span::new(path, *line, *col))));
                }
                let ft = def.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone())
                    .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}'", name, fname), Some(Span::new(path, *line, *col))))?;
                let vt = infer_expr(fval, env, funcs, structs, path)?;
                if !assignable(&vt, &ft) {
                    return Err(MoroError::type_err(format!("type mismatch for field '{}': expected {}, got {}", fname, ty_name(&ft), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
            }
            for (fname, _) in &def {
                if !seen.contains_key(fname) {
                    return Err(MoroError::type_err(format!("missing field '{}' in struct '{}' literal", fname, name), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Struct(name.clone()))
        }
        Expr::Unary { op, expr, line, col } => {
            let t = infer_expr(expr, env, funcs, structs, path)?;
            match op {
                UnaryOp::Neg => if matches!(t, Ty::I32 | Ty::I64) { Ok(t) } else { Err(MoroError::type_err(format!("cannot negate {}", ty_name(&t)), Some(Span::new(path, *line, *col)))) },
                UnaryOp::Not => if t == Ty::Bool { Ok(Ty::Bool) } else { Err(MoroError::type_err(format!("cannot apply ! to {}", ty_name(&t)), Some(Span::new(path, *line, *col)))) },
            }
        }
        Expr::Binary { op, left, right, line, col } => {
            let l = infer_expr(left, env, funcs, structs, path)?;
            let r = infer_expr(right, env, funcs, structs, path)?;
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                    if matches!(l, Ty::I32 | Ty::I64) && matches!(r, Ty::I32 | Ty::I64) {
                        Ok(Ty::I64)
                    } else if matches!(op, BinaryOp::Add) && l == Ty::String && r == Ty::String {
                        Ok(Ty::String)
                    } else {
                        Err(MoroError::type_err(format!("invalid operands for arithmetic: {} and {}", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col))))
                    }
                }
                BinaryOp::Eq | BinaryOp::NotEq => {
                    if l == r || (matches!(l, Ty::I32|Ty::I64) && matches!(r, Ty::I32|Ty::I64)) { Ok(Ty::Bool) }
                    else { Err(MoroError::type_err(format!("cannot compare {} and {}", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col)))) }
                }
                BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => {
                    if (l == r && matches!(l, Ty::I32 | Ty::I64 | Ty::String)) || (matches!(l, Ty::I32|Ty::I64) && matches!(r, Ty::I32|Ty::I64)) { Ok(Ty::Bool) }
                    else { Err(MoroError::type_err(format!("cannot order {} and {}", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col)))) }
                }
            }
        }
        Expr::Call { callee, args, line, col } => {
            if callee == "print" {
                for a in args { infer_expr(a, env, funcs, structs, path)?; }
                return Ok(Ty::Unit);
            }
            if callee == "len" {
                if args.len() != 1 {
                    return Err(MoroError::type_err(format!("len() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col))));
                }
                let at = match &args[0] {
                    Expr::Ident(name, l2, c2) => {
                        let (t, _, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}'", name), Some(Span::new(path, *l2, *c2))))?;
                        if moved { return Err(MoroError::type_err(format!("use of moved value '{}'", name), Some(Span::new(path, *l2, *c2)))); }
                        t
                    }
                    other => infer_expr(other, env, funcs, structs, path)?,
                };
                match at {
                    Ty::Array(_) | Ty::String => return Ok(Ty::I64),
                    other => return Err(MoroError::type_err(format!("len() expects array or string, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                }
            }
            let sig = funcs.get(callee).ok_or_else(|| MoroError::type_err(format!("undefined function '{}'", callee), Some(Span::new(path, *line, *col))))?;
            if sig.params.len() != args.len() {
                return Err(MoroError::type_err(format!("function '{}' expects {} args, got {}", callee, sig.params.len(), args.len()), Some(Span::new(path, *line, *col))));
            }
            for (a, p) in args.iter().zip(sig.params.iter()) {
                let at = infer_expr(a, env, funcs, structs, path)?;
                if !assignable(&at, p) {
                    return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(sig.ret.clone())
        }
    }
}
