use std::collections::HashMap;

use crate::ast::*;
use crate::error::{MoroError, Span};

#[derive(Debug, Clone, PartialEq)]
enum Ty {
    I32,
    I64,
    F64,
    Bool,
    String,
    Unit,
    Array(Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Struct(String, Vec<Ty>),
    Param(String),
    Fn(Vec<Ty>, Box<Ty>),
}

fn from_type_name(t: &TypeName) -> Ty {
    from_type_name_with_params(t, &[])
}

fn from_type_name_with_params(t: &TypeName, scope: &[String]) -> Ty {
    match t {
        TypeName::I32 => Ty::I32,
        TypeName::I64 => Ty::I64,
        TypeName::F64 => Ty::F64,
        TypeName::Bool => Ty::Bool,
        TypeName::String => Ty::String,
        TypeName::Unit => Ty::Unit,
        TypeName::SelfType => Ty::Struct("Self".into(), Vec::new()),
        TypeName::Array(inner) => Ty::Array(Box::new(from_type_name_with_params(inner, scope))),
        TypeName::Option(inner) => Ty::Option(Box::new(from_type_name_with_params(inner, scope))),
        TypeName::Result(ok, err) => Ty::Result(Box::new(from_type_name_with_params(ok, scope)), Box::new(from_type_name_with_params(err, scope))),
        TypeName::Map(k, v) => Ty::Map(Box::new(from_type_name_with_params(k, scope)), Box::new(from_type_name_with_params(v, scope))),
        TypeName::Fn(args, ret) => Ty::Fn(args.iter().map(|a| from_type_name_with_params(a, scope)).collect(), Box::new(from_type_name_with_params(ret, scope))),
        TypeName::Named(name, args) => {
            if args.is_empty() && scope.contains(name) {
                Ty::Param(name.clone())
            } else {
                Ty::Struct(name.clone(), args.iter().map(|a| from_type_name_with_params(a, scope)).collect())
            }
        }
        TypeName::Qualified { module, name, args } => Ty::Struct(format!("{}::{}", module, name), args.iter().map(|a| from_type_name_with_params(a, scope)).collect()),
    }
}

fn from_type_name_ctx(t: &TypeName, scope: &[String], self_ty: &Option<Ty>) -> Ty {
    match t {
        TypeName::SelfType => self_ty.clone().unwrap_or_else(|| Ty::Struct("Self".into(), Vec::new())),
        TypeName::I32 => Ty::I32,
        TypeName::I64 => Ty::I64,
        TypeName::F64 => Ty::F64,
        TypeName::Bool => Ty::Bool,
        TypeName::String => Ty::String,
        TypeName::Unit => Ty::Unit,
        TypeName::Array(inner) => Ty::Array(Box::new(from_type_name_ctx(inner, scope, self_ty))),
        TypeName::Option(inner) => Ty::Option(Box::new(from_type_name_ctx(inner, scope, self_ty))),
        TypeName::Result(ok, err) => Ty::Result(Box::new(from_type_name_ctx(ok, scope, self_ty)), Box::new(from_type_name_ctx(err, scope, self_ty))),
        TypeName::Map(k, v) => Ty::Map(Box::new(from_type_name_ctx(k, scope, self_ty)), Box::new(from_type_name_ctx(v, scope, self_ty))),
        TypeName::Fn(args, ret) => Ty::Fn(args.iter().map(|a| from_type_name_ctx(a, scope, self_ty)).collect(), Box::new(from_type_name_ctx(ret, scope, self_ty))),
        TypeName::Named(name, args) => {
            if args.is_empty() {
                if let Some(Ty::Struct(n, _)) = self_ty && n == name {
                    return self_ty.clone().unwrap();
                }
                if scope.contains(name) { Ty::Param(name.clone()) } else { Ty::Struct(name.clone(), Vec::new()) }
            } else {
                Ty::Struct(name.clone(), args.iter().map(|a| from_type_name_ctx(a, scope, self_ty)).collect())
            }
        }
        TypeName::Qualified { module, name, args } => Ty::Struct(format!("{}::{}", module, name), args.iter().map(|a| from_type_name_ctx(a, scope, self_ty)).collect()),
    }
}

fn collect_params(t: &Ty, out: &mut Vec<String>) {
    match t {
        Ty::Param(n) => { if !out.contains(n) { out.push(n.clone()); } }
        Ty::Struct(_, args) => { for a in args { collect_params(a, out); } }
        Ty::Array(i) | Ty::Option(i) => collect_params(i, out),
        Ty::Result(a, b) | Ty::Map(a, b) => { collect_params(a, out); collect_params(b, out); }
        Ty::Fn(ps, r) => { for p in ps { collect_params(p, out); } collect_params(r, out); }
        _ => {}
    }
}

fn subst_ty(t: &Ty, map: &[(String, Ty)]) -> Ty {
    match t {
        Ty::Param(n) => map.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()).unwrap_or_else(|| t.clone()),
        Ty::Struct(name, args) => Ty::Struct(name.clone(), args.iter().map(|a| subst_ty(a, map)).collect()),
        Ty::Array(inner) => Ty::Array(Box::new(subst_ty(inner, map))),
        Ty::Option(inner) => Ty::Option(Box::new(subst_ty(inner, map))),
        Ty::Result(ok, err) => Ty::Result(Box::new(subst_ty(ok, map)), Box::new(subst_ty(err, map))),
        Ty::Map(k, v) => Ty::Map(Box::new(subst_ty(k, map)), Box::new(subst_ty(v, map))),
        Ty::Fn(params, ret) => Ty::Fn(params.iter().map(|p| subst_ty(p, map)).collect(), Box::new(subst_ty(ret, map))),
        other => other.clone(),
    }
}

fn subst_for_params(params: &[String], args: &[Ty]) -> Vec<(String, Ty)> {
    params.iter().cloned().zip(args.iter().cloned()).collect()
}

fn numeric_rank(t: &Ty) -> Option<u8> {
    match t {
        Ty::I32 => Some(0),
        Ty::I64 => Some(1),
        Ty::F64 => Some(2),
        _ => None,
    }
}

fn infer_params(template: &Ty, actual: &Ty, map: &mut HashMap<String, Ty>, allowed: &[String]) -> bool {
    match (template, actual) {
        (Ty::Param(n), _) => {
            if !allowed.contains(n) {
                return template == actual;
            }
            match map.get(n) {
                None => {
                    map.insert(n.clone(), actual.clone());
                    true
                }
                Some(existing) => {
                    if existing == actual {
                        return true;
                    }
                    match (numeric_rank(existing), numeric_rank(actual)) {
                        (Some(r1), Some(r2)) => {
                            let merged = if r1.max(r2) >= 2 { Ty::F64 } else { Ty::I64 };
                            map.insert(n.clone(), merged);
                            true
                        }
                        _ => false,
                    }
                }
            }
        }
        (Ty::Struct(tn, ta), Ty::Struct(an, aa)) => {
            tn == an && ta.len() == aa.len() && ta.iter().zip(aa.iter()).all(|(x, y)| infer_params(x, y, map, allowed))
        }
        (Ty::Array(x), Ty::Array(y)) => infer_params(x, y, map, allowed),
        (Ty::Option(x), Ty::Option(y)) => infer_params(x, y, map, allowed),
        (Ty::Result(a1, b1), Ty::Result(a2, b2)) => infer_params(a1, a2, map, allowed) && infer_params(b1, b2, map, allowed),
        (Ty::Map(k1, v1), Ty::Map(k2, v2)) => infer_params(k1, k2, map, allowed) && infer_params(v1, v2, map, allowed),
        (Ty::Fn(tp, tr), Ty::Fn(ap, ar)) => {
            tp.len() == ap.len()
                && tp.iter().zip(ap.iter()).all(|(x, y)| infer_params(x, y, map, allowed))
                && infer_params(tr, ar, map, allowed)
        }
        _ => true,
    }
}

fn rewrite_struct_name(t: &Ty, from: &str, to: &str) -> Ty {
    match t {
        Ty::Struct(n, args) => {
            let new_name = if n == from { to.to_string() } else { n.clone() };
            Ty::Struct(new_name, args.iter().map(|a| rewrite_struct_name(a, from, to)).collect())
        }
        Ty::Array(inner) => Ty::Array(Box::new(rewrite_struct_name(inner, from, to))),
        Ty::Option(inner) => Ty::Option(Box::new(rewrite_struct_name(inner, from, to))),
        Ty::Result(ok, err) => Ty::Result(Box::new(rewrite_struct_name(ok, from, to)), Box::new(rewrite_struct_name(err, from, to))),
        Ty::Map(k, v) => Ty::Map(Box::new(rewrite_struct_name(k, from, to)), Box::new(rewrite_struct_name(v, from, to))),
        Ty::Fn(params, ret) => Ty::Fn(params.iter().map(|p| rewrite_struct_name(p, from, to)).collect(), Box::new(rewrite_struct_name(ret, from, to))),
        other => other.clone(),
    }
}

fn ty_name(t: &Ty) -> String {
    match t {
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::String => "string".into(),
        Ty::Unit => "()".into(),
        Ty::Array(inner) => format!("[{}]", ty_name(inner)),
        Ty::Option(inner) => format!("Option[{}]", ty_name(inner)),
        Ty::Result(ok, err) => format!("Result[{}, {}]", ty_name(ok), ty_name(err)),
        Ty::Map(k, v) => format!("Map[{}, {}]", ty_name(k), ty_name(v)),
        Ty::Struct(name, args) => {
            if args.is_empty() {
                name.clone()
            } else {
                format!("{}[{}]", name, args.iter().map(ty_name).collect::<Vec<_>>().join(", "))
            }
        }
        Ty::Param(n) => n.clone(),
        Ty::Fn(params, ret) => format!("fn({}) -> {}", params.iter().map(ty_name).collect::<Vec<_>>().join(", "), ty_name(ret)),
    }
}

fn is_copy(t: &Ty) -> bool {
    match t {
        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::Unit | Ty::Fn(_, _) => true,
        Ty::Option(inner) => is_copy(inner),
        Ty::Result(ok, err) => is_copy(ok) && is_copy(err),
        _ => false,
    }
}

#[derive(Clone)]
struct FnSig {
    params: Vec<Ty>,
    ret: Ty,
    self_mutable: bool,
    type_params: Vec<String>,
}

fn sig_self_mutable(f: &Function) -> bool {
    f.params.first().map(|p| p.name == "self" && p.mutable).unwrap_or(false)
}

fn moved_msg(name: &str) -> String {
    format!("use of moved value '{}' (value was moved earlier; reassign it, or clone() it before moving)", name)
}

// ---- Stage 2: per-param read-only borrow inference (greatest fixpoint) ----
#[derive(Clone, PartialEq, Eq, Hash)]
enum BorrowKey {
    Func(String),
    Method(String, String),
}

#[derive(Clone, Copy, PartialEq)]
enum BorrowMode {
    Borrow,
    Consume,
}

struct BorrowWalker<'a> {
    tracked: HashMap<String, usize>,
    shadow: Vec<std::collections::HashSet<String>>,
    demoted: std::collections::HashSet<usize>,
    summaries: &'a HashMap<BorrowKey, Vec<bool>>,
    module_aliases: &'a std::collections::HashSet<String>,
}

fn pattern_bindings(pat: &Pattern, out: &mut Vec<String>) {
    match pat {
        Pattern::Bind(name, _, _) => out.push(name.clone()),
        Pattern::Some(name, _, _) | Pattern::Ok(name, _, _) | Pattern::Err(name, _, _) => out.push(name.clone()),
        Pattern::Enum { fields, .. } => { for f in fields { pattern_bindings(f, out); } }
        Pattern::Struct { fields, .. } => { for (_, f) in fields { pattern_bindings(f, out); } }
        _ => {}
    }
}

impl<'a> BorrowWalker<'a> {
    fn is_shadowed(&self, name: &str) -> bool {
        self.shadow.iter().rev().any(|s| s.contains(name))
    }

    fn touch(&mut self, name: &str, mode: BorrowMode) {
        if mode == BorrowMode::Consume
            && !self.is_shadowed(name)
            && let Some(&idx) = self.tracked.get(name)
        {
            self.demoted.insert(idx);
        }
    }

    fn root_name<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        match e {
            Expr::Ident(name, _, _) => Some(name),
            Expr::SelfVal(_, _) => Some("self"),
            Expr::Field { target, .. } => self.root_name(target),
            Expr::Index { target, .. } => self.root_name(target),
            Expr::Group(inner) => self.root_name(inner),
            Expr::Try { expr, .. } => self.root_name(expr),
            _ => None,
        }
    }

    fn demote_root(&mut self, e: &Expr) {
        if let Some(name) = self.root_name(e) {
            let name = name.to_string();
            self.touch(&name, BorrowMode::Consume);
        }
    }

    fn push_scope(&mut self, names: &[String]) {
        self.shadow.push(names.iter().cloned().collect());
    }

    fn pop_scope(&mut self) {
        self.shadow.pop();
    }

    fn walk_call_args(&mut self, flags: Option<&[bool]>, args: &[Expr]) {
        for (j, a) in args.iter().enumerate() {
            let mode = if matches!(flags, Some(f) if f.get(j) == Some(&true)) {
                BorrowMode::Borrow
            } else {
                BorrowMode::Consume
            };
            self.walk_expr(a, mode);
        }
    }

    fn walk_block(&mut self, block: &Block, last: Option<BorrowMode>) {
        self.push_scope(&[]);
        self.walk_stmts(&block.stmts, last);
        self.pop_scope();
    }

    fn walk_stmts(&mut self, stmts: &[Stmt], last: Option<BorrowMode>) {
        let n = stmts.len();
        for (i, s) in stmts.iter().enumerate() {
            if i + 1 == n
                && let (Some(m), Stmt::Expr(e)) = (last, s)
            {
                self.walk_expr(e, m);
                continue;
            }
            self.walk_stmt(s);
        }
    }

    fn walk_stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, value, .. } => {
                self.walk_expr(value, BorrowMode::Consume);
                if let Some(top) = self.shadow.last_mut()
                    && self.tracked.contains_key(name)
                {
                    top.insert(name.clone());
                }
            }
            Stmt::Assign { name, value, .. } => {
                let mode = if self.tracked.contains_key(name) && !self.is_shadowed(name) {
                    BorrowMode::Borrow
                } else {
                    BorrowMode::Consume
                };
                self.walk_expr(value, mode);
            }
            Stmt::Expr(e) => self.walk_expr(e, BorrowMode::Borrow),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.walk_expr(v, BorrowMode::Consume);
                }
            }
            Stmt::If { cond, then_block, else_block, .. } => {
                self.walk_expr(cond, BorrowMode::Borrow);
                self.walk_block(then_block, None);
                if let Some(b) = else_block {
                    self.walk_block(b, None);
                }
            }
            Stmt::While { cond, body, .. } => {
                self.walk_expr(cond, BorrowMode::Borrow);
                self.walk_block(body, None);
            }
            Stmt::For { name, iter, body, .. } => {
                self.walk_expr(iter, BorrowMode::Borrow);
                self.push_scope(std::slice::from_ref(name));
                self.walk_block(body, None);
                self.pop_scope();
            }
            Stmt::ForRange { name, start, end, body, .. } => {
                self.walk_expr(start, BorrowMode::Borrow);
                self.walk_expr(end, BorrowMode::Borrow);
                self.push_scope(std::slice::from_ref(name));
                self.walk_block(body, None);
                self.pop_scope();
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Block { block, .. } => { self.walk_block(block, None); }
            Stmt::IndexAssign { target, index, value, .. } => {
                self.demote_root(target);
                self.walk_expr(target, BorrowMode::Borrow);
                self.walk_expr(index, BorrowMode::Borrow);
                self.walk_expr(value, BorrowMode::Consume);
            }
            Stmt::FieldAssign { target, value, .. } => {
                self.demote_root(target);
                self.walk_expr(target, BorrowMode::Borrow);
                self.walk_expr(value, BorrowMode::Consume);
            }
            Stmt::Match { expr, arms, .. } => {
                self.walk_expr(expr, BorrowMode::Borrow);
                for arm in arms {
                    let mut names = Vec::new();
                    pattern_bindings(&arm.pattern, &mut names);
                    self.push_scope(&names);
                    if let Some(g) = &arm.guard { self.walk_expr(g, BorrowMode::Borrow); }
                    self.walk_block(&arm.body, None);
                    self.pop_scope();
                }
            }
        }
    }

    fn walk_expr(&mut self, e: &Expr, mode: BorrowMode) {
        match e {
            Expr::Int(..) | Expr::Float(..) | Expr::Bool(..) | Expr::String(..) => {}
            Expr::InterpolatedString(parts, _, _) => {
                for p in parts {
                    if let InterpPart::Expr(inner) = p {
                        self.walk_expr(inner, BorrowMode::Borrow);
                    }
                }
            }
            Expr::Ident(name, _, _) => self.touch(name, mode),
            Expr::SelfVal(_, _) => self.touch("self", mode),
            Expr::Array { elements, .. } => {
                for el in elements {
                    self.walk_expr(el, BorrowMode::Consume);
                }
            }
            Expr::Index { target, index, .. } => {
                self.walk_expr(target, BorrowMode::Borrow);
                self.walk_expr(index, BorrowMode::Borrow);
            }
            Expr::Field { target, .. } => self.walk_expr(target, BorrowMode::Borrow),
            Expr::StructLit { fields, .. } => {
                for (_, f) in fields {
                    self.walk_expr(f, BorrowMode::Consume);
                }
            }
            Expr::EnumConstruct { fields, .. } => {
                for f in fields {
                    self.walk_expr(f, BorrowMode::Consume);
                }
            }
            Expr::Unary { expr, .. } => self.walk_expr(expr, BorrowMode::Borrow),
            Expr::Binary { left, right, .. } => {
                self.walk_expr(left, BorrowMode::Borrow);
                self.walk_expr(right, BorrowMode::Borrow);
            }
            Expr::Group(inner) => self.walk_expr(inner, mode),
            Expr::Try { expr, .. } => self.walk_expr(expr, mode),
            Expr::Block { block, .. } => self.walk_block(block, Some(mode)),
            Expr::IfExpr { cond, then_block, else_block, .. } => {
                self.walk_expr(cond, BorrowMode::Borrow);
                self.walk_block(then_block, Some(BorrowMode::Consume));
                self.walk_block(else_block, Some(BorrowMode::Consume));
            }
            Expr::Match { expr, arms, .. } => {
                self.walk_expr(expr, BorrowMode::Borrow);
                for arm in arms {
                    let mut names = Vec::new();
                    pattern_bindings(&arm.pattern, &mut names);
                    self.push_scope(&names);
                    if let Some(g) = &arm.guard { self.walk_expr(g, BorrowMode::Borrow); }
                    self.walk_expr(&arm.body, BorrowMode::Consume);
                    self.pop_scope();
                }
            }
            Expr::Lambda { params, body, .. } => {
                let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
                self.push_scope(&names);
                self.walk_stmts(body, None);
                self.pop_scope();
            }
            Expr::Call { module, callee, args, .. } => {
                if let Some(m) = module {
                    let key = BorrowKey::Func(format!("{}::{}", m, callee));
                    let flags = self.summaries.get(&key).cloned();
                    self.walk_call_args(flags.as_deref(), args);
                } else if self.tracked.contains_key(callee) && !self.is_shadowed(callee) {
                    for a in args {
                        self.walk_expr(a, BorrowMode::Consume);
                    }
                } else if let Some(flags) = self.summaries.get(&BorrowKey::Func(callee.clone())).cloned() {
                    self.walk_call_args(Some(&flags), args);
                } else {
                    self.walk_builtin_call(callee, args);
                }
            }
            Expr::Invoke { callee, args, .. } => {
                self.walk_expr(callee, BorrowMode::Borrow);
                for a in args {
                    self.walk_expr(a, BorrowMode::Consume);
                }
            }
            Expr::MethodCall { target, method, args, .. } => {
                self.walk_method_call(target, method, args);
            }
        }
    }

    fn walk_builtin_call(&mut self, callee: &str, args: &[Expr]) {
        let borrow0 = ["len", "clone", "is_empty", "map_keys", "map_values", "is_some", "is_none", "is_ok", "is_err", "to_string", "trim", "to_upper", "to_lower", "parse_int", "parse_float", "read_file", "file_exists", "env_get", "panic"];
        let borrow01 = ["contains", "starts_with", "ends_with", "split", "index_of", "write_file", "assert"];
        let borrow012 = ["replace", "join"];
        let borrow0_rest_consume = ["repeat", "char_at", "substring", "map_get", "map_contains"];
        for (j, a) in args.iter().enumerate() {
            let mode = if callee == "print" {
                BorrowMode::Borrow
            } else if callee == "expect" {
                // the value is extracted (consume); the message is only read
                if j == 0 { BorrowMode::Consume } else { BorrowMode::Borrow }
            } else if borrow0.contains(&callee) {
                if j == 0 { BorrowMode::Borrow } else { BorrowMode::Consume }
            } else if borrow01.contains(&callee) {
                if j <= 1 { BorrowMode::Borrow } else { BorrowMode::Consume }
            } else if borrow012.contains(&callee) {
                if j <= 2 { BorrowMode::Borrow } else { BorrowMode::Consume }
            } else if borrow0_rest_consume.contains(&callee) {
                if j == 0 { BorrowMode::Borrow } else { BorrowMode::Consume }
            } else {
                BorrowMode::Consume
            };
            self.walk_expr(a, mode);
        }
    }

    fn walk_method_call(&mut self, target: &Expr, method: &str, args: &[Expr]) {
        // (1) module alias: lib.f(...)
        if let Expr::Ident(name, _, _) = target {
            if self.module_aliases.contains(name) {
                let key = BorrowKey::Func(format!("{}::{}", name, method));
                let flags = self.summaries.get(&key).cloned();
                self.walk_call_args(flags.as_deref(), args);
                return;
            }
            // (2) static: Type.method(...)
            let skey = BorrowKey::Method(name.clone(), method.to_string());
            if self.summaries.contains_key(&skey) {
                let flags = self.summaries.get(&skey).cloned().unwrap_or_default();
                self.walk_call_args(Some(&flags), args);
                return;
            }
        }
        let dot_read = ["len", "is_empty", "trim", "to_upper", "to_lower", "parse_int", "parse_float", "split", "contains", "starts_with", "ends_with", "index_of", "char_at", "replace", "substring", "keys", "values", "clone"];
        let dot_mut = ["push", "pop", "reverse"];
        if dot_read.contains(&method) {
            self.walk_expr(target, BorrowMode::Borrow);
            for a in args {
                self.walk_expr(a, BorrowMode::Borrow);
            }
            return;
        }
        if dot_mut.contains(&method) {
            self.demote_root(target);
            self.walk_expr(target, BorrowMode::Borrow);
            for a in args {
                self.walk_expr(a, BorrowMode::Consume);
            }
            return;
        }
        // instance method: search any type with this method name
        let mut found: Option<Vec<bool>> = None;
        let mut agree = true;
        for (k, v) in self.summaries.iter() {
            if let BorrowKey::Method(_, m) = k
                && m == method
            {
                match &found {
                    None => found = Some(v.clone()),
                    Some(prev) => { if prev != v { agree = false; } }
                }
            }
        }
        match found {
            Some(flags) if agree => {
                if flags.first() == Some(&true) {
                    self.walk_expr(target, BorrowMode::Borrow);
                } else {
                    self.demote_root(target);
                    self.walk_expr(target, BorrowMode::Borrow);
                }
                for (j, a) in args.iter().enumerate() {
                    let mode = if flags.get(j + 1) == Some(&true) { BorrowMode::Borrow } else { BorrowMode::Consume };
                    self.walk_expr(a, mode);
                }
            }
            _ => {
                self.demote_root(target);
                self.walk_expr(target, BorrowMode::Borrow);
                for a in args {
                    self.walk_expr(a, BorrowMode::Consume);
                }
            }
        }
    }
}

fn compute_borrow_summaries(
    corpus: &[(BorrowKey, &Function)],
    module_aliases: &std::collections::HashSet<String>,
) -> HashMap<BorrowKey, Vec<bool>> {
    let mut summaries: HashMap<BorrowKey, Vec<bool>> = HashMap::new();
    for (key, f) in corpus {
        summaries.entry(key.clone()).or_insert_with(|| vec![true; f.params.len()]);
    }
    let max_iters = corpus.len() + 2;
    for _ in 0..max_iters {
        let mut changed = false;
        for (key, f) in corpus {
            let tracked: HashMap<String, usize> = f.params.iter().enumerate().map(|(i, p)| (p.name.clone(), i)).collect();
            let demoted: std::collections::HashSet<usize> = {
                let mut w = BorrowWalker {
                    tracked,
                    shadow: Vec::new(),
                    demoted: std::collections::HashSet::new(),
                    summaries: &summaries,
                    module_aliases,
                };
                w.walk_block(&f.body, None);
                w.demoted
            };
            if !demoted.is_empty() {
                let cur = summaries.entry(key.clone()).or_insert_with(|| vec![true; f.params.len()]);
                for &idx in &demoted {
                    if idx < cur.len() && cur[idx] {
                        cur[idx] = false;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    summaries
}

fn available_types_hint(structs: &HashMap<String, Vec<(String, Ty)>>) -> String {
    let mut names: Vec<&String> = structs.keys().collect();
    names.sort();
    if names.is_empty() {
        " (no accessible types declared)".to_string()
    } else {
        format!(" (available types: {})", names.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_type_name(t: &TypeName, structs: &HashMap<String, Vec<(String, Ty)>>, struct_params: &HashMap<String, Vec<String>>, enum_params: &HashMap<String, Vec<String>>, allowed: &[String], path: &str, line: usize, col: usize) -> Result<(), MoroError> {
    let arity_of = |name: &str| -> Option<usize> {
        struct_params.get(name).or_else(|| enum_params.get(name)).map(|v| v.len())
    };
    match t {
        TypeName::Array(inner) | TypeName::Option(inner) => validate_type_name(inner, structs, struct_params, enum_params, allowed, path, line, col),
        TypeName::Result(ok, err) => {
            validate_type_name(ok, structs, struct_params, enum_params, allowed, path, line, col)?;
            validate_type_name(err, structs, struct_params, enum_params, allowed, path, line, col)
        }
        TypeName::Map(k, v) => {
            let key_ok = matches!(**k, TypeName::String | TypeName::I32 | TypeName::I64)
                || matches!(&**k, TypeName::Named(n, a) if a.is_empty() && allowed.contains(n));
            if !key_ok {
                return Err(MoroError::type_err(format!("Map key type must be string, i32 or i64, got {}", ty_name(&from_type_name(k))), Some(Span::new(path, line, col))));
            }
            validate_type_name(k, structs, struct_params, enum_params, allowed, path, line, col)?;
            validate_type_name(v, structs, struct_params, enum_params, allowed, path, line, col)
        }
        TypeName::Fn(params, ret) => {
            for p in params {
                validate_type_name(p, structs, struct_params, enum_params, allowed, path, line, col)?;
            }
            validate_type_name(ret, structs, struct_params, enum_params, allowed, path, line, col)
        }
        TypeName::Named(name, args) => {
            if args.is_empty() && allowed.contains(name) {
                return Ok(());
            }
            if name == "Self" || structs.contains_key(name) {
                let expected = arity_of(name).unwrap_or(0);
                if args.len() != expected {
                    return Err(MoroError::type_err(format!("struct '{}' expects {} type argument(s), got {}", name, expected, args.len()), Some(Span::new(path, line, col))));
                }
                for a in args {
                    validate_type_name(a, structs, struct_params, enum_params, allowed, path, line, col)?;
                }
                Ok(())
            } else {
                Err(MoroError::type_err(format!("unknown struct '{}'{}", name, available_types_hint(structs)), Some(Span::new(path, line, col))))
            }
        }
        TypeName::Qualified { module, name, args } => {
            let q = format!("{}::{}", module, name);
            if structs.contains_key(&q) {
                let expected = arity_of(&q).unwrap_or(0);
                if args.len() != expected {
                    return Err(MoroError::type_err(format!("struct '{}' expects {} type argument(s), got {}", q, expected, args.len()), Some(Span::new(path, line, col))));
                }
                for a in args {
                    validate_type_name(a, structs, struct_params, enum_params, allowed, path, line, col)?;
                }
                Ok(())
            } else {
                Err(MoroError::type_err(format!("unknown struct '{}'{}", q, available_types_hint(structs)), Some(Span::new(path, line, col))))
            }
        }
        _ => Ok(()),
    }
}

fn check_dup_type_params(params: &[String], what: &str, path: &str, line: usize, col: usize) -> Result<(), MoroError> {
    let mut seen = std::collections::HashSet::new();
    for p in params {
        if !seen.insert(p.clone()) {
            return Err(MoroError::type_err(format!("duplicate type parameter '{}' in {}", p, what), Some(Span::new(path, line, col))));
        }
    }
    Ok(())
}

fn check_disjoint_params(a: &[String], b: &[String], what: &str, path: &str, line: usize, col: usize) -> Result<(), MoroError> {
    for p in b {
        if a.contains(p) {
            return Err(MoroError::type_err(format!("type parameter '{}' shadows an outer type parameter in {}", p, what), Some(Span::new(path, line, col))));
        }
    }
    Ok(())
}

fn arity_msg(what: &str, expected: usize, got: usize) -> String {
    let noun = if expected == 1 { "argument" } else { "arguments" };
    format!("{} expects {} {}, got {}", what, expected, noun, got)
}

pub fn check(program: &Program, path: &str) -> Result<(), MoroError> {
    check_with_modules(program, path, &HashMap::new())
}

/// Normalized trait-method signature for contract comparison: self types
/// (`Self`, the concrete type name, or `SelfType`) all collapse to
/// `TypeName::SelfType`; parameter names are ignored.
fn trait_sig_key(f: &Function, self_names: &[&str]) -> (Vec<(bool, TypeName)>, TypeName, Vec<String>) {
    fn norm(t: &TypeName, self_names: &[&str]) -> TypeName {
        match t {
            TypeName::Named(n, a) if self_names.contains(&n.as_str()) && a.is_empty() => TypeName::SelfType,
            TypeName::Named(n, a) => TypeName::Named(n.clone(), a.iter().map(|x| norm(x, self_names)).collect()),
            TypeName::Array(x) => TypeName::Array(Box::new(norm(x, self_names))),
            TypeName::Option(x) => TypeName::Option(Box::new(norm(x, self_names))),
            TypeName::Result(x, y) => TypeName::Result(Box::new(norm(x, self_names)), Box::new(norm(y, self_names))),
            TypeName::Map(x, y) => TypeName::Map(Box::new(norm(x, self_names)), Box::new(norm(y, self_names))),
            TypeName::Fn(ts, r) => TypeName::Fn(ts.iter().map(|x| norm(x, self_names)).collect(), Box::new(norm(r, self_names))),
            other => other.clone(),
        }
    }
    let params = f.params.iter().map(|p| {
        let ty = if p.name == "self" { TypeName::SelfType } else { norm(&p.ty, self_names) };
        (p.mutable, ty)
    }).collect::<Vec<_>>();
    let ret = f.return_type.as_ref().map(|t| norm(t, self_names)).unwrap_or(TypeName::Unit);
    (params, ret, f.type_params.clone())
}

/// Substitute trait type parameters with the concrete type arguments
/// from the impl (e.g. for `trait Box<T> { fn get(self) -> T; }` and
/// `impl Box<int> for Sq { fn get(self) -> int {...} }`).
fn type_name_from_arg(s: &str) -> TypeName {
    match s {
        "i32" => TypeName::I32,
        "i64" => TypeName::I64,
        "f64" => TypeName::F64,
        "bool" => TypeName::Bool,
        "string" => TypeName::String,
        _ => TypeName::Named(s.to_string(), Vec::new()),
    }
}

fn subst_type_name(t: &TypeName, subst: &HashMap<String, TypeName>) -> TypeName {
    match t {
        TypeName::Named(n, args) => {
            if args.is_empty()
                && let Some(sub) = subst.get(n) { return sub.clone(); }
            TypeName::Named(n.clone(), args.iter().map(|a| subst_type_name(a, subst)).collect())
        }
        TypeName::Array(x) => TypeName::Array(Box::new(subst_type_name(x, subst))),
        TypeName::Option(x) => TypeName::Option(Box::new(subst_type_name(x, subst))),
        TypeName::Result(x, y) => TypeName::Result(Box::new(subst_type_name(x, subst)), Box::new(subst_type_name(y, subst))),
        TypeName::Map(x, y) => TypeName::Map(Box::new(subst_type_name(x, subst)), Box::new(subst_type_name(y, subst))),
        TypeName::Fn(ts, r) => TypeName::Fn(ts.iter().map(|x| subst_type_name(x, subst)).collect(), Box::new(subst_type_name(r, subst))),
        other => other.clone(),
    }
}

fn subst_function_types(f: &Function, subst: &HashMap<String, TypeName>) -> Function {
    let params = f.params.iter().map(|p| {
        let ty = subst_type_name(&p.ty, subst);
        Param { mutable: p.mutable, name: p.name.clone(), ty }
    }).collect();
    let ret = f.return_type.as_ref().map(|t| subst_type_name(t, subst));
    Function { is_pub: f.is_pub, name: f.name.clone(), type_params: f.type_params.clone(), params, return_type: ret, body: f.body.clone(), line: f.line, col: f.col }
}

/// Validate `impl Trait for Type` blocks against their trait declarations:
/// trait must exist, implementation must be complete, signatures must match,
/// no extra methods, no duplicate trait impls for a type.
fn validate_trait_impls(program: &Program, path: &str) -> Result<(), MoroError> {
    let mut trait_map: HashMap<&str, &TraitDef> = HashMap::new();
    for tr in &program.traits {
        if trait_map.insert(tr.name.as_str(), tr).is_some() {
            return Err(MoroError::type_err(format!("duplicate trait '{}'", tr.name), Some(Span::new(path, tr.line, tr.col))));
        }
    }
    let mut seen: Vec<(&str, &str)> = Vec::new();
    for im in &program.impls {
        let Some(tname) = &im.trait_name else { continue };
        let Some(tr) = trait_map.get(tname.as_str()) else {
            return Err(MoroError::type_err(format!("unknown trait '{}' (declare it with 'trait {} {{ ... }}' in this module)", tname, tname), Some(Span::new(path, im.line, im.col))));
        };
        if seen.contains(&(tname.as_str(), im.name.as_str())) {
            return Err(MoroError::type_err(format!("duplicate impl of trait '{}' for type '{}'", tname, im.name), Some(Span::new(path, im.line, im.col))));
        }
        seen.push((tname.as_str(), im.name.as_str()));
        for f in &im.methods {
            if !tr.methods.iter().any(|m| m.name == f.name) {
                return Err(MoroError::type_err(format!("method '{}' is not part of trait '{}'", f.name, tname), Some(Span::new(path, f.line, f.col))));
            }
        }
        // Concrete type arguments: full types from the parser when
        // present (`impl Box<Option[i64]> for Sq`), else the legacy
        // simple-name strings in `type_params`.
        let provided: Vec<TypeName> = if im.trait_args.is_empty() && !im.type_params.is_empty() {
            im.type_params.iter().map(|s| type_name_from_arg(s)).collect()
        } else {
            im.trait_args.clone()
        };
        if tr.type_params.len() != provided.len() {
            return Err(MoroError::type_err(format!("trait '{}' expects {} type parameter(s), impl for '{}' provides {} (check type arguments)", tname, tr.type_params.len(), im.name, provided.len()), Some(Span::new(path, im.line, im.col))));
        }
        let mut subst: HashMap<String, TypeName> = HashMap::new();
        for (a, b) in tr.type_params.iter().zip(provided.iter()) {
            subst.insert(a.clone(), b.clone());
        }
        for tm in &tr.methods {
            let Some(f) = im.methods.iter().find(|m| m.name == tm.name) else {
                return Err(MoroError::type_err(format!("type '{}' does not implement trait '{}': missing method '{}'", im.name, tname, tm.name), Some(Span::new(path, im.line, im.col))));
            };
            let tm_sub = subst_function_types(tm, &subst);
            if trait_sig_key(&tm_sub, &["Self"]) != trait_sig_key(f, &["Self", &im.name]) {
                return Err(MoroError::type_err(format!("method '{}.{}' signature does not match trait '{}'", im.name, tm.name, tname), Some(Span::new(path, f.line, f.col))));
            }
        }
    }
    Ok(())
}

type ImportedMethodSource<'a> = (Vec<String>, Vec<(String, Ty)>, &'a Function);

pub(crate) fn build_ctx(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<CheckCtx, MoroError> {
    let mut structs: HashMap<String, Vec<(String, Ty)>> = HashMap::new();
    let mut methods: HashMap<String, HashMap<String, FnSig>> = HashMap::new(); // Type -> method -> sig
    let mut funcs: HashMap<String, FnSig> = HashMap::new();
    funcs.insert("print".into(), FnSig { params: vec![], ret: Ty::Unit, self_mutable: false, type_params: Vec::new() });
    let mut struct_params: HashMap<String, Vec<String>> = HashMap::new();
    let mut enum_params: HashMap<String, Vec<String>> = HashMap::new();

    // register module aliases (types/functions resolved on demand in expr checks via module lookup helpers)
    let mut module_aliases: HashMap<String, &Program> = HashMap::new();
    for imp in &program.imports {
        if let Some(alias) = &imp.alias {
            let base = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
            let resolved = if std::path::Path::new(&imp.path).is_absolute() { std::path::PathBuf::from(&imp.path) } else { base.join(&imp.path) };
            let key = resolved.to_string_lossy().to_string();
            if let Some(mp) = modules.get(&key) {
                module_aliases.insert(alias.clone(), mp);
            }
        }
    }

    // Transitively imported modules (direct imports of imports): register
    // their pub structs/enums/methods too, so values of types like
    // `inner::Wrap` returned by an imported re-exporting fn are usable here.
    // Their free functions are NOT registered (no implicit visibility).
    let mut transitive_aliases: HashMap<String, &Program> = HashMap::new();
    {
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut queue: Vec<(String, &Program)> = module_aliases.iter().map(|(a, p)| (a.clone(), *p)).collect();
        while let Some((_a, mp)) = queue.pop() {
            let mp_key = modules.iter().find(|(_, p)| std::ptr::eq(*p, mp)).map(|(k, _)| k.clone());
            let Some(mp_key) = mp_key else { continue };
            let base = std::path::Path::new(&mp_key).parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
            for imp in &mp.imports {
                if let Some(alias2) = &imp.alias {
                    let resolved = if std::path::Path::new(&imp.path).is_absolute() { std::path::PathBuf::from(&imp.path) } else { base.join(&imp.path) };
                    let key = resolved.to_string_lossy().to_string();
                    if !visited.insert(key.clone()) { continue; }
                    if let Some(mp2) = modules.get(&key) {
                        transitive_aliases.entry(alias2.clone()).or_insert(mp2);
                        queue.push((alias2.clone(), mp2));
                    }
                }
            }
        }
    }

    // collect local structs
    for s in &program.structs {
        if structs.contains_key(&s.name) {
            return Err(MoroError::type_err(format!("duplicate struct '{}'", s.name), Some(Span::new(path, s.line, s.col))));
        }
        check_dup_type_params(&s.type_params, &format!("struct '{}'", s.name), path, s.line, s.col)?;
        let mut fields = Vec::new();
        let mut seen = HashMap::new();
        for f in &s.fields {
            if seen.insert(f.name.clone(), true).is_some() {
                return Err(MoroError::type_err(format!("duplicate field '{}' in struct '{}'", f.name, s.name), Some(Span::new(path, s.line, s.col))));
            }
            fields.push((f.name.clone(), from_type_name_with_params(&f.ty, &s.type_params)));
        }
        structs.insert(s.name.clone(), fields);
        struct_params.insert(s.name.clone(), s.type_params.clone());
    }
    // collect local enums (registered as placeholder struct entries so that
    // validate_type_name and type hints see them; distinguished via `enums`)
    let mut enums: HashMap<String, Vec<(String, Vec<Ty>)>> = HashMap::new();
    for e in &program.enums {
        if enums.contains_key(&e.name) {
            return Err(MoroError::type_err(format!("duplicate enum '{}'", e.name), Some(Span::new(path, e.line, e.col))));
        }
        if structs.contains_key(&e.name) {
            return Err(MoroError::type_err(format!("duplicate type '{}'", e.name), Some(Span::new(path, e.line, e.col))));
        }
        check_dup_type_params(&e.type_params, &format!("enum '{}'", e.name), path, e.line, e.col)?;
        let mut variants = Vec::new();
        let mut seen_variants = HashMap::new();
        for v in &e.variants {
            if seen_variants.insert(v.name.clone(), true).is_some() {
                return Err(MoroError::type_err(format!("duplicate variant '{}' in enum '{}'", v.name, e.name), Some(Span::new(path, e.line, e.col))));
            }
            variants.push((v.name.clone(), v.fields.iter().map(|f| from_type_name_with_params(f, &e.type_params)).collect::<Vec<_>>()));
        }
        enums.insert(e.name.clone(), variants);
        enum_params.insert(e.name.clone(), e.type_params.clone());
        structs.insert(e.name.clone(), vec![]);
    }
    // collect imported pub structs as qualified aliases (direct + transitive)
    for (alias, mp) in module_aliases.iter().chain(&transitive_aliases) {
        for s in &mp.structs {
            if s.is_pub {
                let qname = format!("{}::{}", alias, s.name);
                let mut fields = Vec::new();
                for f in &s.fields { fields.push((f.name.clone(), from_type_name_with_params(&f.ty, &s.type_params))); }
                structs.insert(qname.clone(), fields.clone());
                structs.entry(s.name.clone()).or_insert(fields);
                struct_params.insert(qname.clone(), s.type_params.clone());
                struct_params.entry(s.name.clone()).or_insert_with(|| s.type_params.clone());
            }
        }
    }

    // imported pub enums need placeholder struct entries before local
    // function signatures are validated (qualified enum types in rets/params)
    for (alias, mp) in module_aliases.iter().chain(&transitive_aliases) {
        for e in &mp.enums {
            if e.is_pub {
                let qname = format!("{}::{}", alias, e.name);
                structs.entry(qname.clone()).or_default();
                structs.entry(e.name.clone()).or_default();
                enum_params.entry(qname).or_insert_with(|| e.type_params.clone());
                enum_params.entry(e.name.clone()).or_insert_with(|| e.type_params.clone());
            }
        }
    }

    // validate field types now that all struct names are known
    for s in &program.structs {
        for f in &s.fields {
            validate_type_name(&f.ty, &structs, &struct_params, &enum_params, &s.type_params, path, s.line, s.col)?;
        }
    }
    // validate enum payload types (enum names already in `structs` as placeholders)
    for e in &program.enums {
        for v in &e.variants {
            for f in &v.fields {
                validate_type_name(f, &structs, &struct_params, &enum_params, &e.type_params, path, e.line, e.col)?;
            }
        }
    }

    // collect functions
    let mut user_func_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for f in &program.functions {
        if !user_func_names.insert(f.name.clone()) {
            return Err(MoroError::type_err(format!("duplicate function '{}'", f.name), Some(Span::new(path, f.line, f.col))));
        }
        check_dup_type_params(&f.type_params, &format!("function '{}'", f.name), path, f.line, f.col)?;
        for p in &f.params {
            validate_type_name(&p.ty, &structs, &struct_params, &enum_params, &f.type_params, path, f.line, f.col)?;
        }
        if let Some(rt) = &f.return_type {
            validate_type_name(rt, &structs, &struct_params, &enum_params, &f.type_params, path, f.line, f.col)?;
        }
        let params = f.params.iter().map(|p| from_type_name_with_params(&p.ty, &f.type_params)).collect::<Vec<_>>();
        let ret = f.return_type.as_ref().map(|t| from_type_name_with_params(t, &f.type_params)).unwrap_or(Ty::Unit);
        funcs.insert(f.name.clone(), FnSig { params, ret, self_mutable: false, type_params: f.type_params.clone() });
    }
    // methods from class/struct bodies
    for s in &program.structs {
        let m = methods.entry(s.name.clone()).or_default();
        for f in &s.methods {
            if m.contains_key(&f.name) {
                return Err(MoroError::type_err(format!("duplicate method '{}.{}'", s.name, f.name), Some(Span::new(path, f.line, f.col))));
            }
            check_dup_type_params(&f.type_params, &format!("method '{}'", f.name), path, f.line, f.col)?;
            check_disjoint_params(&s.type_params, &f.type_params, &format!("method '{}'", f.name), path, f.line, f.col)?;
            let mut scope = s.type_params.clone();
            scope.extend(f.type_params.iter().cloned());
            for p in &f.params {
                if p.name != "self" {
                    validate_type_name(&p.ty, &structs, &struct_params, &enum_params, &scope, path, f.line, f.col)?;
                }
            }
            if let Some(rt) = &f.return_type {
                let is_owner = matches!(rt, TypeName::SelfType) || matches!(rt, TypeName::Named(n, a) if n == &s.name && a.is_empty());
                if !is_owner {
                    validate_type_name(rt, &structs, &struct_params, &enum_params, &scope, path, f.line, f.col)?;
                }
            }
            let self_ty_for_conv = Some(Ty::Struct(s.name.clone(), s.type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>()));
            let params = f.params.iter().map(|p| from_type_name_ctx(&p.ty, &scope, &self_ty_for_conv)).collect::<Vec<_>>();
            let ret = match &f.return_type { Some(t) => from_type_name_ctx(t, &scope, &self_ty_for_conv), None => Ty::Unit };
            m.insert(f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f), type_params: f.type_params.clone() });
        }
    }
    // impl methods
    for im in &program.impls {
        let known = structs.contains_key(&im.name)
            || module_aliases.values().any(|mp| mp.structs.iter().any(|s| s.name == im.name));
        if !known {
            return Err(MoroError::type_err(format!("unknown impl target '{}'", im.name), Some(Span::new(path, im.line, im.col))));
        }
        check_dup_type_params(&im.type_params, &format!("impl '{}'", im.name), path, im.line, im.col)?;
        let target_params = struct_params.get(&im.name).or_else(|| enum_params.get(&im.name)).cloned();
        if im.trait_name.is_none()
            && let Some(tp) = &target_params && tp.len() != im.type_params.len() {
            return Err(MoroError::type_err(format!("impl '{}' must declare {} type parameter(s) to match its definition, got {}", im.name, tp.len(), im.type_params.len()), Some(Span::new(path, im.line, im.col))));
        }
        let m = methods.entry(im.name.clone()).or_default();
        for f in &im.methods {
            if m.contains_key(&f.name) {
                return Err(MoroError::type_err(format!("duplicate method '{}.{}'", im.name, f.name), Some(Span::new(path, f.line, f.col))));
            }
            check_dup_type_params(&f.type_params, &format!("method '{}'", f.name), path, f.line, f.col)?;
            check_disjoint_params(&im.type_params, &f.type_params, &format!("method '{}'", f.name), path, f.line, f.col)?;
            let mut scope = im.type_params.clone();
            scope.extend(f.type_params.iter().cloned());
            for p in &f.params {
                if p.name != "self" {
                    validate_type_name(&p.ty, &structs, &struct_params, &enum_params, &scope, path, f.line, f.col)?;
                }
            }
            if let Some(rt) = &f.return_type {
                let is_owner = matches!(rt, TypeName::SelfType) || matches!(rt, TypeName::Named(n, a) if n == &im.name && a.is_empty());
                if !is_owner {
                    validate_type_name(rt, &structs, &struct_params, &enum_params, &scope, path, f.line, f.col)?;
                }
            }
            let self_ty_for_conv = Some(Ty::Struct(im.name.clone(), im.type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>()));
            let rename: Vec<(String, Ty)> = match &target_params {
                Some(tp) => im.type_params.iter().zip(tp.iter()).map(|(a, b)| (a.clone(), Ty::Param(b.clone()))).collect(),
                None => Vec::new(),
            };
            let params = f.params.iter().map(|p| subst_ty(&from_type_name_ctx(&p.ty, &scope, &self_ty_for_conv), &rename)).collect::<Vec<_>>();
            let ret = match &f.return_type { Some(t) => subst_ty(&from_type_name_ctx(t, &scope, &self_ty_for_conv), &rename), None => Ty::Unit };
            m.insert(f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f), type_params: f.type_params.clone() });
        }
    }
    validate_trait_impls(program, path)?;
    // imported module pub functions and methods
    for (alias, mp) in &module_aliases {
        for f in &mp.functions {
            if f.is_pub {
                let params = f.params.iter().map(|p| from_type_name_with_params(&p.ty, &f.type_params)).collect::<Vec<_>>();
                let params: Vec<Ty> = params.iter().map(|t| { let mut out = t.clone(); for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); } for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); } out }).collect();
                let ret = f.return_type.as_ref().map(|t| from_type_name_with_params(t, &f.type_params)).unwrap_or(Ty::Unit);
                let ret = { let mut out = ret; for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); } for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); } out };
                funcs.insert(format!("{}::{}", alias, f.name), FnSig { params, ret, self_mutable: false, type_params: f.type_params.clone() });
            }
        }
    }
    // imported (direct + transitive) pub struct methods and pub enums
    for (alias, mp) in module_aliases.iter().chain(&transitive_aliases) {
        for s in &mp.structs {
            if s.is_pub {
                let qname = format!("{}::{}", alias, s.name);
                let mut sigs: Vec<(String, FnSig)> = Vec::new();
                let mut sources: Vec<ImportedMethodSource<'_>> = Vec::new();
                for f in &s.methods { sources.push((s.type_params.clone(), Vec::new(), f)); }
                for im in mp.impls.iter().filter(|im| im.name == s.name) {
                    let rename: Vec<(String, Ty)> = im.type_params.iter().zip(s.type_params.iter()).map(|(a, b)| (a.clone(), Ty::Param(b.clone()))).collect();
                    for f in &im.methods { sources.push((im.type_params.clone(), rename.clone(), f)); }
                }
                for (owner_params, rename, f) in &sources {
                    if f.is_pub {
                        let mut scope = owner_params.clone();
                        scope.extend(f.type_params.iter().cloned());
                        let self_ty_conv = Some(Ty::Struct(qname.clone(), owner_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>()));
                        let params = f.params.iter().map(|p| {
                            let ty = if p.name == "self" {
                                Ty::Struct(qname.clone(), s.type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>())
                            } else {
                                from_type_name_ctx(&p.ty, &scope, &self_ty_conv)
                            };
                            let ty2 = subst_ty(&ty, rename);
                            let mut out = ty2;
                            for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); }
                            for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); }
                            out
                        }).collect::<Vec<_>>();
                        let ret0 = f.return_type.as_ref().map(|t| from_type_name_ctx(t, &scope, &self_ty_conv)).unwrap_or(Ty::Unit);
                        let ret0 = if let Ty::Struct(n, args) = &ret0 { if n == &s.name { Ty::Struct(qname.clone(), args.clone()) } else { ret0.clone() } } else { ret0.clone() };
                        let ret1 = subst_ty(&ret0, rename);
                        let ret = { let mut out = ret1; for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); } for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); } out };
                        sigs.push((f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f), type_params: f.type_params.clone() }));
                    }
                }
                // Also register these methods under the plain type name, with
                // self/return types rewritten back to plain, so values whose
                // static type resolved to the plain name (e.g. a factory fn
                // returning Counter) can call imported methods. The qualified
                // entry above keeps the existing qname semantics; the plain
                // entry only fills gaps (local types win).
                let qm = methods.entry(qname.clone()).or_default();
                for (mname, sig) in &sigs {
                    qm.entry(mname.clone()).or_insert_with(|| sig.clone());
                }
                let pm = methods.entry(s.name.clone()).or_default();
                for (mname, sig) in &sigs {
                    pm.entry(mname.clone()).or_insert(FnSig {
                        params: sig.params.iter().map(|t| rewrite_struct_name(t, &qname, &s.name)).collect(),
                        ret: rewrite_struct_name(&sig.ret, &qname, &s.name),
                        self_mutable: sig.self_mutable,
                        type_params: sig.type_params.clone(),
                    });
                }
            }
        }
        for e in &mp.enums {
            if e.is_pub {
                let qname = format!("{}::{}", alias, e.name);
                let mut payloads: Vec<(String, Vec<Ty>)> = e.variants.iter().map(|v| (v.name.clone(), v.fields.iter().map(|f| from_type_name_with_params(f, &e.type_params)).collect())).collect();
                for os in &mp.structs { payloads = payloads.iter().map(|(vn, tys)| (vn.clone(), tys.iter().map(|t| rewrite_struct_name(t, &os.name, &format!("{}::{}", alias, os.name))).collect())).collect(); }
                for oe in &mp.enums { payloads = payloads.iter().map(|(vn, tys)| (vn.clone(), tys.iter().map(|t| rewrite_struct_name(t, &oe.name, &format!("{}::{}", alias, oe.name))).collect())).collect(); }
                enums.insert(qname.clone(), payloads.clone());
                enums.entry(e.name.clone()).or_insert(payloads);
                enum_params.insert(qname.clone(), e.type_params.clone());
                enum_params.entry(e.name.clone()).or_insert_with(|| e.type_params.clone());
                structs.insert(qname.clone(), vec![]);
                structs.entry(e.name.clone()).or_insert(vec![]);
                // Register pub impl methods of imported enums (mirrors the
                // struct registration above): values typed `alias::Enum`
                // resolve methods by that qualified name.
                let mut sigs: Vec<(String, FnSig)> = Vec::new();
                for im in mp.impls.iter().filter(|im| im.name == e.name) {
                    let rename: Vec<(String, Ty)> = im.type_params.iter().zip(e.type_params.iter()).map(|(a, b)| (a.clone(), Ty::Param(b.clone()))).collect();
                    for f in &im.methods {
                        if f.is_pub {
                            let mut scope = im.type_params.clone();
                            scope.extend(f.type_params.iter().cloned());
                            let self_ty_conv = Some(Ty::Struct(qname.clone(), im.type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>()));
                            let params = f.params.iter().map(|p| {
                                let ty = if p.name == "self" {
                                    Ty::Struct(qname.clone(), e.type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>())
                                } else {
                                    from_type_name_ctx(&p.ty, &scope, &self_ty_conv)
                                };
                                let ty2 = subst_ty(&ty, &rename);
                                let mut out = ty2;
                                for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); }
                                for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); }
                                out
                            }).collect::<Vec<_>>();
                            let ret0 = f.return_type.as_ref().map(|t| from_type_name_ctx(t, &scope, &self_ty_conv)).unwrap_or(Ty::Unit);
                            let ret0 = if let Ty::Struct(n, args) = &ret0 { if n == &e.name { Ty::Struct(qname.clone(), args.clone()) } else { ret0.clone() } } else { ret0.clone() };
                            let ret1 = subst_ty(&ret0, &rename);
                            let ret = { let mut out = ret1; for os in &mp.structs { out = rewrite_struct_name(&out, &os.name, &format!("{}::{}", alias, os.name)); } for oe in &mp.enums { out = rewrite_struct_name(&out, &oe.name, &format!("{}::{}", alias, oe.name)); } out };
                            sigs.push((f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f), type_params: f.type_params.clone() }));
                        }
                    }
                }
                let qm = methods.entry(qname.clone()).or_default();
                for (mname, sig) in &sigs {
                    qm.entry(mname.clone()).or_insert_with(|| sig.clone());
                }
                let pm = methods.entry(e.name.clone()).or_default();
                for (mname, sig) in &sigs {
                    pm.entry(mname.clone()).or_insert(FnSig {
                        params: sig.params.iter().map(|t| rewrite_struct_name(t, &qname, &e.name)).collect(),
                        ret: rewrite_struct_name(&sig.ret, &qname, &e.name),
                        self_mutable: sig.self_mutable,
                        type_params: sig.type_params.clone(),
                    });
                }
            }
        }
    }

    // Stage 2: borrow summaries from bodies in this ctx key space.
    let alias_keys: std::collections::HashSet<String> = module_aliases.keys().cloned().collect();
    let mut corpus: Vec<(BorrowKey, &Function)> = Vec::new();
    for f in &program.functions {
        corpus.push((BorrowKey::Func(f.name.clone()), f));
    }
    let mut local_methods: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    for s in &program.structs {
        for m in &s.methods {
            corpus.push((BorrowKey::Method(s.name.clone(), m.name.clone()), m));
            local_methods.insert((s.name.clone(), m.name.clone()));
        }
    }
    for im in &program.impls {
        for m in &im.methods {
            corpus.push((BorrowKey::Method(im.name.clone(), m.name.clone()), m));
            local_methods.insert((im.name.clone(), m.name.clone()));
        }
    }
    for (alias, mp) in &module_aliases {
        for f in &mp.functions {
            if f.is_pub {
                corpus.push((BorrowKey::Func(format!("{}::{}", alias, f.name)), f));
            }
        }
        for s in &mp.structs {
            if !s.is_pub { continue; }
            let qname = format!("{}::{}", alias, s.name);
            let mut srcs: Vec<&Function> = Vec::new();
            for m in &s.methods {
                if m.is_pub { srcs.push(m); }
            }
            for im in &mp.impls {
                if im.name == s.name {
                    for m in &im.methods {
                        if m.is_pub { srcs.push(m); }
                    }
                }
            }
            for m in srcs {
                corpus.push((BorrowKey::Method(qname.clone(), m.name.clone()), m));
                if !local_methods.contains(&(s.name.clone(), m.name.clone())) {
                    corpus.push((BorrowKey::Method(s.name.clone(), m.name.clone()), m));
                }
            }
        }
    }
    let summaries = compute_borrow_summaries(&corpus, &alias_keys);
    let mut func_borrowed: HashMap<String, Vec<bool>> = HashMap::new();
    let mut method_borrowed: HashMap<(String, String), Vec<bool>> = HashMap::new();
    for (k, v) in summaries {
        match k {
            BorrowKey::Func(n) => { func_borrowed.insert(n, v); }
            BorrowKey::Method(t, m) => { method_borrowed.insert((t, m), v); }
        }
    }

    Ok(CheckCtx { user_func_names, funcs, structs, enums, methods, struct_params, enum_params, scope_params: Vec::new(), module_aliases: alias_keys, func_borrowed, method_borrowed, self_ty: None, path: path.to_string(), ret_ty: Ty::Unit })
}

pub fn check_with_modules(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<(), MoroError> {
    let ctx = build_ctx(program, path, modules)?;

    // main not required for library modules; run() will report if missing

    for f in &program.functions {
        check_function(f, &ctx, None, &[])?;
    }
    for s in &program.structs {
        for m in &s.methods { check_function(m, &ctx, Some(&s.name), &s.type_params)?; }
    }
    for tr in &program.traits {
        for m in &tr.methods { check_function(m, &ctx, Some(&tr.name), &tr.type_params)?; }
    }
    for im in &program.impls {
        for m in &im.methods { check_function(m, &ctx, Some(&im.name), &im.type_params)?; }
    }
    Ok(())
}

pub(crate) fn check_one_function(f: &Function, ctx: &CheckCtx, self_name: Option<&str>, owner_type_params: &[String]) -> Result<(), MoroError> {
    check_function(f, ctx, self_name, owner_type_params)
}


pub(crate) struct CheckCtx {
    user_func_names: std::collections::HashSet<String>,
    funcs: HashMap<String, FnSig>,
    structs: HashMap<String, Vec<(String, Ty)>>,
    enums: HashMap<String, Vec<(String, Vec<Ty>)>>,
    methods: HashMap<String, HashMap<String, FnSig>>,
    struct_params: HashMap<String, Vec<String>>,
    enum_params: HashMap<String, Vec<String>>,
    scope_params: Vec<String>,
    module_aliases: std::collections::HashSet<String>,
    func_borrowed: HashMap<String, Vec<bool>>,
    method_borrowed: HashMap<(String, String), Vec<bool>>,
    self_ty: Option<Ty>,
    path: String,
    ret_ty: Ty,
}

struct Env {
    scopes: Vec<HashMap<String, (Ty, bool, bool)>>, // type, mutable, moved
}

impl Env {
    fn new() -> Self { Self { scopes: vec![HashMap::new()] } }
    fn push(&mut self) { self.scopes.push(HashMap::new()); }
    fn pop(&mut self) { self.scopes.pop(); }
    fn define(&mut self, name: String, ty: Ty, mutable: bool) {
        if self.scopes.is_empty() { self.scopes.push(HashMap::new()); }
        if let Some(s) = self.scopes.last_mut() { s.insert(name, (ty, mutable, false)); }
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

    fn merge_moved_from(&mut self, other: &[HashMap<String, (Ty, bool, bool)>]) {
        // mark moved if moved in either self or other
        for (i, scope) in self.scopes.iter_mut().enumerate() {
            if let Some(os) = other.get(i) {
                for (k, v) in scope.iter_mut() {
                    if let Some(ov) = os.get(k)
                        && ov.2 {
                        v.2 = true;
                    }
                }
            }
        }
    }
}

fn pat_lc(pat: &Pattern) -> (usize, usize) {
    match pat {
        Pattern::Wildcard(l, c) | Pattern::None(l, c) => (*l, *c),
        Pattern::Some(_, l, c) | Pattern::Ok(_, l, c) | Pattern::Err(_, l, c)
        | Pattern::Int(_, l, c) | Pattern::Str(_, l, c) | Pattern::Bool(_, l, c)
        | Pattern::Bind(_, l, c) => (*l, *c),
        Pattern::Enum { line, col, .. } => (*line, *col),
        Pattern::Struct { line, col, .. } => (*line, *col),
    }
}

fn pattern_display(pat: &Pattern) -> String {
    match pat {
        Pattern::Wildcard(_, _) => "_".to_string(),
        Pattern::None(_, _) => "None".to_string(),
        Pattern::Some(_, _, _) => "Some".to_string(),
        Pattern::Ok(_, _, _) => "Ok".to_string(),
        Pattern::Err(_, _, _) => "Err".to_string(),
        Pattern::Int(v, _, _) => v.to_string(),
        Pattern::Str(s, _, _) => format!("\"{}\"", s),
        Pattern::Bool(b, _, _) => b.to_string(),
        Pattern::Bind(name, _, _) => name.clone(),
        Pattern::Enum { enum_name, variant, .. } => format!("{}::{}", enum_name, variant),
        Pattern::Struct { name, .. } => format!("{} {{ .. }}", name),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum FieldCov { Any, Some, None, Ok, Err, True, False, Other }

// Coverage kind of one field sub-pattern within an enum-variant pattern.
fn sub_pattern_cov(pat: &Pattern) -> FieldCov {
    match pat {
        Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _) => FieldCov::Any,
        Pattern::Some(_, _, _) => FieldCov::Some,
        Pattern::None(_, _) => FieldCov::None,
        Pattern::Ok(_, _, _) => FieldCov::Ok,
        Pattern::Err(_, _, _) => FieldCov::Err,
        Pattern::Bool(b, _, _) => if *b { FieldCov::True } else { FieldCov::False },
        Pattern::Enum { fields, .. } => if fields.iter().all(|f| sub_pattern_cov(f) == FieldCov::Any) { FieldCov::Any } else { FieldCov::Other },
        Pattern::Struct { fields, .. } => if fields.iter().all(|(_, f)| sub_pattern_cov(f) == FieldCov::Any) { FieldCov::Any } else { FieldCov::Other },
        _ => FieldCov::Other,
    }
}

// A variant is partition-covered when some field position i is covered by the
// arms whose other fields are all catch-all: Any, or (Option: Some+None),
// (Result: Ok+Err), (bool: true+false) for that field's type.
fn variant_partition_covered(arms: &[(String, Vec<Ty>, Vec<FieldCov>)], variant: &str) -> bool {
    let mine: Vec<(&Vec<Ty>, &Vec<FieldCov>)> = arms.iter().filter(|(v, _, _)| v == variant).map(|(_, p, c)| (p, c)).collect();
    if mine.is_empty() { return false; }
    let payload = &mine[0].0;
    for i in 0..payload.len() {
        let mut kinds: Vec<FieldCov> = Vec::new();
        for (_, covs) in &mine {
            if covs.iter().enumerate().all(|(j, c)| j == i || *c == FieldCov::Any) {
                kinds.push(covs[i]);
            }
        }
        let covered = kinds.contains(&FieldCov::Any)
            || (matches!(payload[i], Ty::Option(_)) && kinds.contains(&FieldCov::Some) && kinds.contains(&FieldCov::None))
            || (matches!(payload[i], Ty::Result(_, _)) && kinds.contains(&FieldCov::Ok) && kinds.contains(&FieldCov::Err))
            || (payload[i] == Ty::Bool && kinds.contains(&FieldCov::True) && kinds.contains(&FieldCov::False));
        if covered { return true; }
    }
    payload.is_empty()
}

// Same partition rule for struct patterns: every field position must be
// covered (Any, or Option: Some+None, Result: Ok+Err, bool: true+false)
// by the union of the arms' covs for that position.
fn struct_partition_covered(arms: &[(Vec<Ty>, Vec<FieldCov>)]) -> bool {
    if arms.is_empty() { return false; }
    let payload = &arms[0].0;
    for i in 0..payload.len() {
        let mut kinds: Vec<FieldCov> = Vec::new();
        for (_, covs) in arms {
            kinds.push(covs[i]);
        }
        let covered = kinds.contains(&FieldCov::Any)
            || (matches!(payload[i], Ty::Option(_)) && kinds.contains(&FieldCov::Some) && kinds.contains(&FieldCov::None))
            || (matches!(payload[i], Ty::Result(_, _)) && kinds.contains(&FieldCov::Ok) && kinds.contains(&FieldCov::Err))
            || (payload[i] == Ty::Bool && kinds.contains(&FieldCov::True) && kinds.contains(&FieldCov::False));
        if !covered { return false; }
    }
    true
}

// Returns true when the (sub)pattern is catch-all (_ or binding).
fn check_sub_pattern(pat: &Pattern, ty: &Ty, env: &mut Env, ctx: &CheckCtx) -> Result<bool, MoroError> {
    let (line, col) = pat_lc(pat);
    let path = &ctx.path;
    match (pat, ty) {
        (Pattern::Wildcard(_, _), _) => Ok(true),
        (Pattern::Bind(name, _, _), _) => { env.define(name.clone(), ty.clone(), false); Ok(true) }
        (Pattern::Int(_, _, _), Ty::I32 | Ty::I64) => Ok(false),
        (Pattern::Str(_, _, _), Ty::String) => Ok(false),
        (Pattern::Bool(_, _, _), Ty::Bool) => Ok(false),
        (Pattern::None(_, _), Ty::Option(_)) => Ok(false),
        (Pattern::Some(name, _, _), Ty::Option(inner)) => { env.define(name.clone(), (**inner).clone(), false); Ok(false) }
        (Pattern::Ok(name, _, _), Ty::Result(ok, _)) => { env.define(name.clone(), (**ok).clone(), false); Ok(false) }
        (Pattern::Err(name, _, _), Ty::Result(_, err)) => { env.define(name.clone(), (**err).clone(), false); Ok(false) }
        (Pattern::Enum { enum_name, variant, fields, line: l2, col: c2 }, Ty::Struct(tn, targs))
            if (enum_name == tn || tn.ends_with(&format!("::{}", enum_name)) || enum_name.ends_with(&format!("::{}", tn))) && (ctx.enums.contains_key(enum_name) || ctx.enums.contains_key(tn)) => {
            check_pattern_fields(fields, if ctx.enums.contains_key(tn) { tn.as_str() } else { enum_name.as_str() }, variant, targs, env, ctx, *l2, *c2).map(|t| t.0)
        }
        (Pattern::Struct { name, fields, line: l2, col: c2 }, Ty::Struct(tn, targs))
            if name == tn && !ctx.enums.contains_key(name) => {
            check_struct_pattern_fields(fields, name, targs, env, ctx, *l2, *c2).map(|t| t.0)
        }
        _ => Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pattern_display(pat), ty_name(ty)), Some(Span::new(path, line, col)))),
    }
}

#[allow(clippy::too_many_arguments)]
fn check_pattern_fields(fields: &[Pattern], enum_name: &str, variant: &str, targs: &[Ty], env: &mut Env, ctx: &CheckCtx, line: usize, col: usize) -> Result<(bool, Vec<Ty>, Vec<FieldCov>), MoroError> {
    let path = &ctx.path;
    let variants = ctx.enums.get(enum_name).ok_or_else(|| MoroError::type_err(format!("unknown enum '{}'", enum_name), Some(Span::new(path, line, col))))?;
    let payload = variants.iter().find(|(n, _)| n == variant).map(|(_, tys)| tys.clone())
        .ok_or_else(|| MoroError::type_err(format!("enum '{}' has no variant '{}' (available variants: {})", enum_name, variant, variants.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, line, col))))?;
    let subst_vec = subst_for_params(ctx.enum_params.get(enum_name).map(|v| v.as_slice()).unwrap_or(&[]), targs);
    let payload: Vec<Ty> = payload.iter().map(|t| subst_ty(t, &subst_vec)).collect();
    let what = format!("variant '{}::{}'", enum_name, variant);
    if fields.len() != payload.len() {
        return Err(MoroError::type_err(arity_msg(&what, payload.len(), fields.len()), Some(Span::new(path, line, col))));
    }
    let mut all_catchall = true;
    let mut covs = Vec::with_capacity(fields.len());
    for (sub, sty) in fields.iter().zip(payload.iter()) {
        if !check_sub_pattern(sub, sty, env, ctx)? { all_catchall = false; }
        covs.push(sub_pattern_cov(sub));
    }
    Ok((all_catchall, payload, covs))
}

fn check_struct_pattern_fields(fields: &[(String, Pattern)], struct_name: &str, targs: &[Ty], env: &mut Env, ctx: &CheckCtx, line: usize, col: usize) -> Result<(bool, Vec<Ty>, Vec<FieldCov>), MoroError> {
    let path = &ctx.path;
    let def = ctx.structs.get(struct_name).cloned()
        .ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", struct_name), Some(Span::new(path, line, col))))?;
    let subst_vec = subst_for_params(ctx.struct_params.get(struct_name).map(|v| v.as_slice()).unwrap_or(&[]), targs);
    let mut seen: Vec<String> = Vec::new();
    let mut all_catchall = true;
    // covs/tys aligned to declaration order; fields not mentioned in the
    // pattern are catch-all for exhaustiveness purposes.
    let ftys: Vec<Ty> = def.iter().map(|(_, t)| subst_ty(t, &subst_vec)).collect();
    let mut fcovs: Vec<FieldCov> = vec![FieldCov::Any; def.len()];
    for (fname, sub) in fields {
        if seen.contains(fname) {
            return Err(MoroError::type_err(format!("duplicate field '{}' in struct pattern", fname), Some(Span::new(path, line, col))));
        }
        seen.push(fname.clone());
        let fidx = def.iter().position(|(n, _)| n == fname)
            .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", struct_name, fname, def.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, line, col))))?;
        let ft = ftys[fidx].clone();
        if !check_sub_pattern(sub, &ft, env, ctx)? { all_catchall = false; }
        fcovs[fidx] = sub_pattern_cov(sub);
    }
    Ok((all_catchall, ftys, fcovs))
}

fn check_function(f: &Function, ctx: &CheckCtx, self_name: Option<&str>, owner_type_params: &[String]) -> Result<(), MoroError> {
    let mut env = Env::new();
    let self_ty = self_name.map(|n| Ty::Struct(n.to_string(), owner_type_params.iter().map(|x| Ty::Param(x.clone())).collect::<Vec<_>>()));
    let mut scope_params: Vec<String> = owner_type_params.to_vec();
    for x in &f.type_params { if !scope_params.contains(x) { scope_params.push(x.clone()); } }
    let mut local_ctx = CheckCtx {
        user_func_names: ctx.user_func_names.clone(),
        funcs: ctx.funcs.clone(),
        structs: ctx.structs.clone(),
        enums: ctx.enums.clone(),
        methods: ctx.methods.clone(),
        struct_params: ctx.struct_params.clone(),
        enum_params: ctx.enum_params.clone(),
        scope_params: scope_params.clone(),
        module_aliases: ctx.module_aliases.clone(),
        func_borrowed: ctx.func_borrowed.clone(),
        method_borrowed: ctx.method_borrowed.clone(),
        self_ty: self_ty.clone(),
        path: ctx.path.clone(),
        ret_ty: Ty::Unit,
    };
    for p in &f.params {
        let ty = if p.name == "self" && self_name.is_some() {
            self_ty.clone().unwrap()
        } else {
            from_type_name_ctx(&p.ty, &scope_params, &self_ty)
        };
        let mutable = p.mutable;
        env.define(p.name.clone(), ty, mutable);
    }
    let ret = match &f.return_type {
        Some(t) => from_type_name_ctx(t, &scope_params, &self_ty),
        None => Ty::Unit,
    };
    local_ctx.ret_ty = ret.clone();
    let saw_return = check_block(&f.body, &mut env, &local_ctx, &ret, 0)?;
    if ret != Ty::Unit && !saw_return {
        return Err(MoroError::type_err(
            format!("function '{}' may not return a value on all paths", f.name),
            Some(Span::new(&local_ctx.path, f.line, f.col)),
        ));
    }
    Ok(())
}


fn check_block(block: &Block, env: &mut Env, ctx: &CheckCtx, ret: &Ty, loop_depth: usize) -> Result<bool, MoroError> {
    env.push();
    let mut always_returns = false;
    for stmt in &block.stmts {
        let r = check_stmt(stmt, env, ctx, ret, loop_depth)?;
        if r { always_returns = true; }
    }
    env.pop();
    Ok(always_returns)
}

fn check_mutable_root(base: &Expr, env: &Env, ctx: &CheckCtx, what: &str) -> Result<(), MoroError> {
    let path = &ctx.path;
    match base {
        Expr::Ident(name, l2, c2) => {
            if let Some((_, mutable, moved)) = env.lookup(name) {
                if moved { return Err(MoroError::type_err(moved_msg(name), Some(Span::new(path, *l2, *c2)))); }
                if !mutable { return Err(MoroError::type_err(format!("{}() requires a mutable array: '{}' is immutable (declare it with 'let mut {}')", what, name, name), Some(Span::new(path, *l2, *c2)))); }
            }
            Ok(())
        }
        Expr::SelfVal(l2, c2) => {
            if let Some((_, mutable, moved)) = env.lookup("self") {
                if moved { return Err(MoroError::type_err(moved_msg("self").to_string(), Some(Span::new(path, *l2, *c2)))); }
                if !mutable { return Err(MoroError::type_err(format!("{}() requires a mutable array: 'self' is immutable (use a 'mut self' method)", what), Some(Span::new(path, *l2, *c2)))); }
            }
            Ok(())
        }
        Expr::Field { target: inner, .. } => check_mutable_root(inner, env, ctx, what),
        Expr::Index { target: inner, .. } => check_mutable_root(inner, env, ctx, what),
        _ => Ok(()),
    }
}

fn resolve_mut_field_base_ty(base: &Expr, env: &mut Env, ctx: &CheckCtx, line: usize, col: usize) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    match base {
        Expr::Ident(name, l2, c2) => {
            let (t, mutable, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), Some(Span::new(path, *l2, *c2))))?;
            if moved { return Err(MoroError::type_err(moved_msg(name), Some(Span::new(path, *l2, *c2)))); }
            if !mutable { return Err(MoroError::type_err(format!("cannot assign to immutable variable '{}'", name), Some(Span::new(path, *l2, *c2)))); }
            Ok(t)
        }
        Expr::SelfVal(l2, c2) => {
            let (t, mutable, moved) = env.lookup("self").ok_or_else(|| MoroError::type_err("undefined 'self' (only available inside method bodies)", Some(Span::new(path, *l2, *c2))))?;
            if moved { return Err(MoroError::type_err(moved_msg("self").to_string(), Some(Span::new(path, *l2, *c2)))); }
            if !mutable { return Err(MoroError::type_err("cannot assign to immutable variable 'self'", Some(Span::new(path, *l2, *c2)))); }
            Ok(t)
        }
        Expr::Field { target: inner, field, line: fl, col: fc } => {
            let tt = resolve_mut_field_base_ty(inner, env, ctx, *fl, *fc)?;
            let (sname, targs) = match tt {
                Ty::Struct(n, a) => (n, a),
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *fl, *fc)))),
            };
            let fields = ctx.structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *fl, *fc))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, fields.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *fl, *fc))))?;
            Ok(subst_ty(&ft, &subst_for_params(ctx.struct_params.get(&sname).map(|v| v.as_slice()).unwrap_or(&[]), &targs)))
        }
        Expr::Index { target: inner, index, line: il, col: ic } => {
            let tt = resolve_mut_field_base_ty(inner, env, ctx, *il, *ic)?;
            let it = infer_expr(index, env, ctx)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be an integer (i32 or i64), got {}", ty_name(&it)), Some(Span::new(path, *il, *ic))));
            }
            match tt {
                Ty::Array(inner) => Ok(*inner),
                Ty::String => Err(MoroError::type_err("cannot assign to an index of a string: strings are immutable".to_string(), Some(Span::new(path, *il, *ic)))),
                other => Err(MoroError::type_err(format!("cannot index into {}: expected an array", ty_name(&other)), Some(Span::new(path, *il, *ic)))),
            }
        }
        _ => Err(MoroError::type_err("assignment target must be a mutable variable, field, or index path", Some(Span::new(path, line, col)))),
    }
}

#[allow(clippy::type_complexity)]
fn check_stmt(stmt: &Stmt, env: &mut Env, ctx: &CheckCtx, ret: &Ty, loop_depth: usize) -> Result<bool, MoroError> {
    let path = &ctx.path;
    let _funcs = &ctx.funcs;
    let _structs = &ctx.structs;
    match stmt {
        Stmt::Let { name, mutable, ty, value, line, col } => {
            if let Some(tn) = ty {
                validate_type_name(tn, &ctx.structs, &ctx.struct_params, &ctx.enum_params, &ctx.scope_params, path, *line, *col)?;
            }
            let decl_ty = ty.as_ref().map(|t| from_type_name_ctx(t, &ctx.scope_params, &ctx.self_ty));
            let vt = match (value, &decl_ty) {
                (Expr::Array { elements, .. }, Some(Ty::Array(inner))) if elements.is_empty() => Ty::Array(inner.clone()),
                _ => infer_expr_ex(value, env, ctx, decl_ty.as_ref())?,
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
            let (vt, mutable, _moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), Some(Span::new(path, *line, *col))))?;
            if !mutable {
                return Err(MoroError::type_err(format!("cannot assign to immutable variable '{}'", name), Some(Span::new(path, *line, *col))));
            }
            let et = infer_expr_ex(value, env, ctx, Some(&vt))?;
            if !assignable(&et, &vt) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&vt), ty_name(&et)), Some(Span::new(path, *line, *col))));
            }
            let _ = env.assign_clear_moved(name);
            Ok(false)
        }
        Stmt::Block { block, .. } => check_block(block, env, ctx, ret, loop_depth),
        Stmt::IndexAssign { target, index, value, line, col } => {
            let it = infer_expr(index, env, ctx)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be an integer (i32 or i64), got {}", ty_name(&it)), Some(Span::new(path, *line, *col))));
            }
            let elem_ty = match target {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    let t = resolve_mut_field_base_ty(target, env, ctx, *line, *col)?;
                    match t {
                        Ty::Array(inner) => *inner,
                        Ty::String => return Err(MoroError::type_err("cannot assign to an index of a string: strings are immutable", Some(Span::new(path, *line, *col)))),
                        other => return Err(MoroError::type_err(format!("cannot index into {}: expected an array", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    }
                }
                _ => return Err(MoroError::type_err("index assignment target must be a mutable variable, field, or index path", Some(Span::new(path, *line, *col)))),
            };
            let vt = infer_expr_ex(value, env, ctx, Some(&elem_ty))?;
            if !assignable(&vt, &elem_ty) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
        Stmt::FieldAssign { target, field, value, line, col } => {
            let tt = resolve_mut_field_base_ty(target, env, ctx, *line, *col)?;
            let (sname, targs) = match tt {
                Ty::Struct(n, a) => (n, a),
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let fields = ctx.structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, fields.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))?;
            let ft = subst_ty(&ft, &subst_for_params(ctx.struct_params.get(&sname).map(|v| v.as_slice()).unwrap_or(&[]), &targs));
            let vt = infer_expr_ex(value, env, ctx, Some(&ft))?;
            if !assignable(&vt, &ft) {
                return Err(MoroError::type_err(format!("type mismatch: expected {}, got {}", ty_name(&ft), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(false)
        }
        Stmt::Expr(e) => { infer_expr(e, env, ctx)?; Ok(false) }
        Stmt::Return { value, line, col } => {
            let vt = match value { Some(e) => infer_expr_ex(e, env, ctx, Some(ret))?, None => Ty::Unit };
            if !assignable(&vt, ret) {
                return Err(MoroError::type_err(format!("return type mismatch: expected {}, got {}", ty_name(ret), ty_name(&vt)), Some(Span::new(path, *line, *col))));
            }
            Ok(true)
        }
        Stmt::If { cond, then_block, else_block, line, col } => {
            let ct = infer_expr(cond, env, ctx)?;
            if ct != Ty::Bool {
                return Err(MoroError::type_err(format!("if condition must be bool: expected bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col))));
            }
            let snap_cond = env.snapshot();
            let tr = check_block(then_block, env, ctx, ret, loop_depth)?;
            let snap_then = env.snapshot();
            env.restore(snap_cond.clone());
            let (er, snap_else) = if let Some(eb) = else_block {
                let er = check_block(eb, env, ctx, ret, loop_depth)?;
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
            let ct = infer_expr(cond, env, ctx)?;
            if ct != Ty::Bool {
                return Err(MoroError::type_err(format!("while condition must be bool: expected bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col))));
            }
            let snap_cond = env.snapshot();
            check_block(body, env, ctx, ret, loop_depth + 1)?;
            let snap_body = env.snapshot();
            // Loop-head re-check (ownership fixpoint): vars moved by one
            // iteration must not be usable by the next iteration.
            env.restore(snap_cond.clone());
            env.merge_moved_from(&snap_body);
            infer_expr(cond, env, ctx)?;
            check_block(body, env, ctx, ret, loop_depth + 1)?;
            let snap_body = env.snapshot();
            env.restore(snap_cond);
            env.merge_moved_from(&snap_body);
            Ok(false) // may not execute
        }
        Stmt::For { name, iter, body, line, col } => {
            let it_ty = match iter {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => peek_expr_type(iter, env, ctx)?,
                _ => infer_expr(iter, env, ctx)?,
            };
            let elem_ty = match it_ty {
                Ty::Array(inner) => *inner,
                other => return Err(MoroError::type_err(format!("for loop expects array, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let snap_pre = env.snapshot();
            env.push();
            env.define(name.clone(), elem_ty.clone(), false);
            let mut always_returns = false;
            for stmt in &body.stmts {
                let r = check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
                if r { always_returns = true; }
            }
            let snap_body = env.snapshot();
            env.pop();
            // Loop-head re-check (ownership fixpoint).
            env.restore(snap_pre.clone());
            env.merge_moved_from(&snap_body);
            env.push();
            env.define(name.clone(), elem_ty.clone(), false);
            for stmt in &body.stmts {
                check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
            }
            let snap_body = env.snapshot();
            env.pop();
            env.restore(snap_pre);
            env.merge_moved_from(&snap_body);
            let _ = always_returns;
            Ok(false) // may not execute
        }
        Stmt::ForRange { name, start, end, inclusive: _, body, line, col } => {
            let st = infer_expr(start, env, ctx)?;
            let en = infer_expr(end, env, ctx)?;
            let elem_ty = match (&st, &en) {
                (Ty::I32, Ty::I32) => Ty::I32,
                (Ty::I64, Ty::I64) => Ty::I64,
                _ => return Err(MoroError::type_err(format!("range bounds must be both i32 or both i64, got {} and {}", ty_name(&st), ty_name(&en)), Some(Span::new(path, *line, *col)))),
            };
            let snap_pre = env.snapshot();
            env.push();
            env.define(name.clone(), elem_ty.clone(), false);
            let mut always_returns = false;
            for stmt in &body.stmts {
                let r = check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
                if r { always_returns = true; }
            }
            let snap_body = env.snapshot();
            env.pop();
            // Loop-head re-check (ownership fixpoint).
            env.restore(snap_pre.clone());
            env.merge_moved_from(&snap_body);
            env.push();
            env.define(name.clone(), elem_ty.clone(), false);
            for stmt in &body.stmts {
                check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
            }
            let snap_body = env.snapshot();
            env.pop();
            env.restore(snap_pre);
            env.merge_moved_from(&snap_body);
            let _ = always_returns;
            Ok(false)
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
        Stmt::Match { expr, arms, line, col } => {
            // Matching peeks at the scrutinee (pattern payloads are clones,
            // like field reads); the scrutinee variable stays usable.
            let st = peek_expr_type(expr, env, ctx)?;
            if arms.is_empty() {
                return Err(MoroError::type_err("match must have at least one arm", Some(Span::new(path, *line, *col))));
            }
            let mut has_wild = false;
            let mut has_some = false;
            let mut has_none = false;
            let mut has_ok = false;
            let mut has_err = false;
            let mut seen_ints: Vec<i64> = Vec::new();
            let mut seen_strs: Vec<String> = Vec::new();
            let mut seen_true = false;
            let mut seen_false = false;
            let mut covered_enum_variants: Vec<String> = Vec::new();
            let mut struct_catchall = false;
            let mut enum_field_arms: Vec<(String, Vec<Ty>, Vec<FieldCov>)> = Vec::new();
            let mut struct_field_arms: Vec<(Vec<Ty>, Vec<FieldCov>)> = Vec::new();
            let snap_before = env.snapshot();
            let mut arm_snaps: Vec<Vec<HashMap<String, (Ty, bool, bool)>>> = Vec::new();
            let mut all_return = true;
            for arm in arms {
                env.restore(snap_before.clone());
                env.push();
                let cov_snap = (has_wild, has_some, has_none, has_ok, has_err, seen_ints.clone(), seen_strs.clone(), seen_true, seen_false, covered_enum_variants.clone(), struct_catchall, enum_field_arms.clone(), struct_field_arms.clone());
                match (&arm.pattern, &st) {
                    (Pattern::Wildcard(_, _), _) => {
                        if has_wild { return Err(MoroError::type_err("duplicate wildcard pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_wild = true;
                    }
                    (Pattern::None(_, _), Ty::Option(_)) => {
                        if has_none { return Err(MoroError::type_err("duplicate None pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_none = true;
                    }
                    (Pattern::Some(name, _, _), Ty::Option(inner)) => {
                        if has_some { return Err(MoroError::type_err("duplicate Some pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_some = true;
                        env.define(name.clone(), *inner.clone(), false);
                    }
                    (Pattern::Ok(name, _, _), Ty::Result(ok, _)) => {
                        if has_ok { return Err(MoroError::type_err("duplicate Ok pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_ok = true;
                        env.define(name.clone(), *ok.clone(), false);
                    }
                    (Pattern::Err(name, _, _), Ty::Result(_, err)) => {
                        if has_err { return Err(MoroError::type_err("duplicate Err pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_err = true;
                        env.define(name.clone(), *err.clone(), false);
                    }
                    (Pattern::Int(v, _, _), Ty::I32 | Ty::I64) => {
                        if seen_ints.contains(v) { return Err(MoroError::type_err("duplicate integer pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        seen_ints.push(*v);
                    }
                    (Pattern::Str(s, _, _), Ty::String) => {
                        if seen_strs.contains(s) { return Err(MoroError::type_err("duplicate string pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        seen_strs.push(s.clone());
                    }
                    (Pattern::Bool(b, _, _), Ty::Bool) => {
                        if *b && seen_true { return Err(MoroError::type_err("duplicate boolean pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        if !*b && seen_false { return Err(MoroError::type_err("duplicate boolean pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        if *b { seen_true = true; } else { seen_false = true; }
                    }
                    (Pattern::Bind(name, _, _), _) => {
                        if has_wild { return Err(MoroError::type_err("duplicate wildcard pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_wild = true;
                        env.define(name.clone(), st.clone(), false);
                    }
                    (Pattern::Enum { enum_name, variant, fields, line: pl, col: pc }, Ty::Struct(tn, targs)) if (enum_name == tn || tn.ends_with(&format!("::{}", enum_name)) || enum_name.ends_with(&format!("::{}", tn))) && (ctx.enums.contains_key(enum_name) || ctx.enums.contains_key(tn)) => {
                        if covered_enum_variants.contains(variant) { return Err(MoroError::type_err(format!("duplicate variant '{}' pattern", variant), Some(Span::new(path, arm.line, arm.col)))); }
                        let (covers, payload, covs) = check_pattern_fields(fields, if ctx.enums.contains_key(tn) { tn.as_str() } else { enum_name.as_str() }, variant, targs, env, ctx, *pl, *pc)?;
                        enum_field_arms.push((variant.clone(), payload, covs));
                        if covers { covered_enum_variants.push(variant.clone()); }
                    }
                    (Pattern::Struct { name, fields, line: pl, col: pc }, Ty::Struct(tn, targs)) if name == tn && !ctx.enums.contains_key(name) => {
                        let (covers, ftys, fcovs) = check_struct_pattern_fields(fields, name, targs, env, ctx, *pl, *pc)?; struct_field_arms.push((ftys, fcovs));
                        if covers { if struct_catchall { return Err(MoroError::type_err("duplicate wildcard pattern".to_string(), Some(Span::new(path, *pl, *pc)))); } struct_catchall = true; }
                    }
                    (pat, _) => {
                        let pname = pattern_display(pat);
                        return Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pname, ty_name(&st)), Some(Span::new(path, arm.line, arm.col))));
                    }
                }
                if let Some(g) = &arm.guard {
                    let gt = infer_expr(g, env, ctx)?;
                    if gt != Ty::Bool { return Err(MoroError::type_err(format!("match guard must be bool, got {}", ty_name(&gt)), Some(Span::new(path, arm.line, arm.col)))); }
                    (has_wild, has_some, has_none, has_ok, has_err, seen_ints, seen_strs, seen_true, seen_false, covered_enum_variants, struct_catchall, enum_field_arms, struct_field_arms) = cov_snap;
                }
                let r = check_block(&arm.body, env, ctx, ret, loop_depth)?;
                // check_block pushes/pops its own scope; but we pushed a pattern-binding scope - pop it
                env.pop();
                if !r { all_return = false; }
                arm_snaps.push(env.snapshot());
            }
            // exhaustiveness
            let enum_exhaustive = match &st { Ty::Struct(n, _) => ctx.enums.get(n).map(|vs| vs.iter().all(|(v, _)| covered_enum_variants.contains(v) || variant_partition_covered(&enum_field_arms, v))).unwrap_or(false), _ => false };
            let exhaustive = has_wild || struct_catchall || struct_partition_covered(&struct_field_arms) || enum_exhaustive || (matches!(st, Ty::Option(_)) && has_some && has_none) || (matches!(st, Ty::Result(_, _)) && has_ok && has_err) || (matches!(st, Ty::Bool) && seen_true && seen_false);
            if !exhaustive {
                return Err(MoroError::type_err(format!("non-exhaustive match on {}", ty_name(&st)), Some(Span::new(path, *line, *col))));
            }
            env.restore(snap_before);
            for s in &arm_snaps { env.merge_moved_from(s); }
            Ok(all_return)
        }
    }
}


fn arg_is_peekable(e: &Expr) -> bool {
    match e {
        Expr::Ident(..) | Expr::SelfVal(..) => true,
        Expr::Field { target, .. } => arg_is_peekable(target),
        Expr::Index { target, .. } => arg_is_peekable(target),
        Expr::Group(inner) => arg_is_peekable(inner),
        Expr::Try { expr, .. } => arg_is_peekable(expr),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn check_generic_call_args(sig: &FnSig, args: &[Expr], offset: usize, borrowed: Option<&[bool]>, env: &mut Env, ctx: &CheckCtx, path: &str, line: usize, col: usize, what: &str, expected: Option<&Ty>) -> Result<Ty, MoroError> {
    let expected_args = sig.params.len().saturating_sub(offset);
    if args.len() != expected_args {
        return Err(MoroError::type_err(arity_msg(what, expected_args, args.len()), Some(Span::new(path, line, col))));
    }
    if sig.type_params.is_empty() {
        for (j, a) in args.iter().enumerate() {
            let p = &sig.params[offset + j];
            let is_borrowed = matches!(borrowed, Some(b) if b.get(j) == Some(&true)) && arg_is_peekable(a);
            let at = if is_borrowed { peek_expr_type(a, env, ctx)? } else { infer_expr_ex(a, env, ctx, Some(p))? };
            if !assignable(&at, p) {
                return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, line, col))));
            }
        }
        return Ok(sig.ret.clone());
    }
    let mut arg_tys: Vec<Ty> = Vec::new();
    for (j, a) in args.iter().enumerate() {
        let is_borrowed = matches!(borrowed, Some(b) if b.get(j) == Some(&true)) && arg_is_peekable(a);
        arg_tys.push(if is_borrowed { peek_expr_type(a, env, ctx)? } else { infer_expr(a, env, ctx)? });
    }
    let mut map: HashMap<String, Ty> = HashMap::new();
    for (j, at) in arg_tys.iter().enumerate() {
        let templ = &sig.params[offset + j];
        if !infer_params(templ, at, &mut map, &sig.type_params) {
            return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(templ), ty_name(at)), Some(Span::new(path, line, col))));
        }
    }
    if let Some(exp) = expected.filter(|exp| !infer_params(&sig.ret, exp, &mut map, &sig.type_params)) {
        return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(&sig.ret), ty_name(exp)), Some(Span::new(path, line, col))));
    }
    for p in &sig.type_params {
        if !map.contains_key(p) {
            return Err(MoroError::type_err(format!("cannot infer type parameter '{}' for {}", p, what), Some(Span::new(path, line, col))));
        }
    }
    let subst_vec: Vec<(String, Ty)> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (j, at) in arg_tys.iter().enumerate() {
        let sp = subst_ty(&sig.params[offset + j], &subst_vec);
        if !assignable(at, &sp) {
            return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(&sp), ty_name(at)), Some(Span::new(path, line, col))));
        }
    }
    Ok(subst_ty(&sig.ret, &subst_vec))
}

fn ty_name_suffix_eq(a: &str, b: &str) -> bool {
    if a == b { return true; }
    let suffix = |full: &str, plain: &str| {
        full.len() > plain.len() + 2 && full.ends_with(plain) && full.as_bytes()[full.len() - plain.len() - 2] == b':' && full.as_bytes()[full.len() - plain.len() - 1] == b':'
    };
    suffix(a, b) || suffix(b, a)
}

fn assignable(from: &Ty, to: &Ty) -> bool {
    if from == to { return true; }
    match (from, to) {
        (Ty::I64, Ty::I32) | (Ty::I32, Ty::I64) => true,
        (Ty::I32, Ty::F64) | (Ty::I64, Ty::F64) => true,
        (Ty::Array(a), Ty::Array(b)) => assignable(a, b),
        (Ty::Option(a), Ty::Option(b)) => assignable(a, b),
        (Ty::Result(ao, ae), Ty::Result(bo, be)) => assignable(ao, bo) && assignable(ae, be),
        (Ty::Struct(an, aargs), Ty::Struct(bn, bargs)) => ty_name_suffix_eq(an, bn) && aargs.len() == bargs.len() && aargs.iter().zip(bargs.iter()).all(|(a, b)| assignable(a, b)),
        (Ty::Fn(fp, fr), Ty::Fn(tp, tr)) => fp.len() == tp.len() && tp.iter().zip(fp.iter()).all(|(t, f)| assignable(t, f)) && assignable(fr, tr),
        _ => false,
    }
}

fn is_numeric(t: &Ty) -> bool {
    matches!(t, Ty::I32 | Ty::I64 | Ty::F64)
}

fn try_result_type(inner: &Ty, ctx: &CheckCtx, line: usize, col: usize) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    match inner {
        Ty::Option(t) => match &ctx.ret_ty {
            Ty::Option(rt) if assignable(t, rt) => Ok((**t).clone()),
            other => Err(MoroError::type_err(format!("`?` on Option[{}] requires the enclosing function to return Option[_], but it returns {}", ty_name(t), ty_name(other)), Some(Span::new(path, line, col)))),
        },
        Ty::Result(ok, err) => match &ctx.ret_ty {
            Ty::Result(_, rerr) if assignable(err, rerr) => Ok((**ok).clone()),
            other => Err(MoroError::type_err(format!("`?` on Result[{}, {}] requires the enclosing function to return Result[_, {}], but it returns {}", ty_name(ok), ty_name(err), ty_name(err), ty_name(other)), Some(Span::new(path, line, col)))),
        },
        other => Err(MoroError::type_err(format!("`?` can only be used on Option or Result values, got {}", ty_name(other)), Some(Span::new(path, line, col)))),
    }
}

fn check_block_value_ty(block: &Block, env: &mut Env, ctx: &CheckCtx, ret: &Ty) -> Result<Ty, MoroError> {
    env.push();
    let mut result = Ok(Ty::Unit);
    let n = block.stmts.len();
    for (i, s) in block.stmts.iter().enumerate() {
        if i + 1 == n {
            match s {
                Stmt::Expr(e) => { result = infer_expr_ex(e, env, ctx, Some(ret)); }
                Stmt::Return { value: Some(e), line, col } => {
                    // A block ending in `return v` diverges; type it as v's type
                    // so enclosing match arms / if branches unify with it.
                    let vt = infer_expr_ex(e, env, ctx, Some(ret))?;
                    if assignable(&vt, ret) {
                        result = Ok(vt);
                    } else {
                        result = Err(MoroError::type_err(format!("return type mismatch: expected {}, got {}", ty_name(ret), ty_name(&vt)), Some(Span::new(&ctx.path, *line, *col))));
                    }
                }
                _ => { result = check_stmt(s, env, ctx, ret, 0).map(|_| Ty::Unit); }
            }
        } else {
            result = check_stmt(s, env, ctx, ret, 0).map(|_| Ty::Unit);
        }
        if result.is_err() { break; }
    }
    env.pop();
    result
}

fn unify_branch_ty(a: &Ty, b: &Ty) -> Option<Ty> {
    if a == b { return Some(a.clone()); }
    if is_numeric(a) && is_numeric(b) {
        return Some(if matches!(a, Ty::F64) || matches!(b, Ty::F64) { Ty::F64 } else { Ty::I64 });
    }
    if assignable(a, b) { return Some(b.clone()); }
    if assignable(b, a) { return Some(a.clone()); }
    None
}

fn infer_expr(expr: &Expr, env: &mut Env, ctx: &CheckCtx) -> Result<Ty, MoroError> {
    infer_expr_ex(expr, env, ctx, None)
}

fn peek_expr_type(expr: &Expr, env: &mut Env, ctx: &CheckCtx) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    let structs = &ctx.structs;
    match expr {
        Expr::Ident(name, line, col) => {
            if let Some((t, _, moved)) = env.lookup(name) {
                if moved { return Err(MoroError::type_err(moved_msg(name), Some(Span::new(path, *line, *col)))); }
                return Ok(t);
            }
            if let Some(sig) = ctx.funcs.get(name) {
                return Ok(Ty::Fn(sig.params.clone(), Box::new(sig.ret.clone())));
            }
            Err(MoroError::type_err(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), Some(Span::new(path, *line, *col))))
        }
        Expr::SelfVal(line, col) => {
            let (t, _, moved) = env.lookup("self").ok_or_else(|| MoroError::type_err("undefined 'self' (only available inside method bodies)", Some(Span::new(path, *line, *col))))?;
            if moved { return Err(MoroError::type_err(moved_msg("self"), Some(Span::new(path, *line, *col)))); }
            Ok(t)
        }
        Expr::Field { target, field, line, col } => {
            let tt = peek_expr_type(target, env, ctx)?;
            let (sname, targs) = match tt {
                Ty::Struct(n, a) => (n, a),
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            if ctx.enums.contains_key(&sname) {
                return Err(MoroError::type_err(format!("enum '{}' has no field '{}' (use match to access variant payload)", sname, field), Some(Span::new(path, *line, *col))));
            }
            let fields = structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let subst_vec = subst_for_params(ctx.struct_params.get(&sname).map(|v| v.as_slice()).unwrap_or(&[]), &targs);
            fields.iter().find(|(n, _)| n == field).map(|(_, t)| subst_ty(t, &subst_vec))
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, fields.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))
        }
        Expr::Index { target, index, line, col } => {
            let it = infer_expr(index, env, ctx)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be an integer (i32 or i64), got {}", ty_name(&it)), Some(Span::new(path, *line, *col))));
            }
            let tt = peek_expr_type(target, env, ctx)?;
            match tt {
                Ty::Array(inner) => Ok(*inner),
                Ty::String => Ok(Ty::String),
                other => Err(MoroError::type_err(format!("cannot index into {}: expected an array or string", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::Group(inner) => peek_expr_type(inner, env, ctx),
        Expr::Try { expr, line, col } => {
            let inner_ty = peek_expr_type(expr, env, ctx)?;
            try_result_type(&inner_ty, ctx, *line, *col)
        }
        other => infer_expr(other, env, ctx),
    }
}


fn dot_str_arg(a: &Expr, env: &mut Env, ctx: &CheckCtx, what: &str, line: usize, col: usize) -> Result<(), MoroError> {
    let t = peek_expr_type(a, env, ctx)?;
    if t != Ty::String { return Err(MoroError::type_err(format!("{} expects string argument, got {}", what, ty_name(&t)), Some(Span::new(&ctx.path, line, col)))); }
    Ok(())
}

fn dot_int_arg(a: &Expr, env: &mut Env, ctx: &CheckCtx, what: &str, line: usize, col: usize) -> Result<(), MoroError> {
    let t = infer_expr(a, env, ctx)?;
    if !matches!(t, Ty::I32 | Ty::I64) { return Err(MoroError::type_err(format!("{} expects integer argument, got {}", what, ty_name(&t)), Some(Span::new(&ctx.path, line, col)))); }
    Ok(())
}

fn dot_array_elem(target: &Expr, env: &mut Env, ctx: &CheckCtx, what: &str, line: usize, col: usize) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    match target {
        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
            check_mutable_root(target, env, ctx, what)?;
            let t = resolve_mut_field_base_ty(target, env, ctx, line, col)?;
            match t { Ty::Array(inner) => Ok(*inner), other => Err(MoroError::type_err(format!("array method '{}' expects an array receiver, got {}", what, ty_name(&other)), Some(Span::new(path, line, col)))) }
        }
        _ => Err(MoroError::type_err(format!("array method '{}' requires a mutable array variable, field, or index path as receiver", what), Some(Span::new(path, line, col)))),
    }
}

fn check_dot_method(tt: &Ty, target: &Expr, method: &str, args: &[Expr], env: &mut Env, ctx: &CheckCtx, span: Span) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    let line = span.line;
    let col = span.col;
    let err = |msg: String| MoroError::type_err(msg, Some(Span::new(path, line, col)));
    match tt {
        Ty::String => {
            match method {
                "len" => { if !args.is_empty() { return Err(err(arity_msg("string method 'len'", 0, args.len()))); } Ok(Ty::I64) }
                "trim" => { if !args.is_empty() { return Err(err(arity_msg("string method 'trim'", 0, args.len()))); } Ok(Ty::String) }
                "parse_int" => { if !args.is_empty() { return Err(err(arity_msg("string method 'parse_int'", 0, args.len()))); } Ok(Ty::Result(Box::new(Ty::I64), Box::new(Ty::String))) }
                "parse_float" => { if !args.is_empty() { return Err(err(arity_msg("string method 'parse_float'", 0, args.len()))); } Ok(Ty::Result(Box::new(Ty::F64), Box::new(Ty::String))) }
                "is_empty" => { if !args.is_empty() { return Err(err(arity_msg("string method 'is_empty'", 0, args.len()))); } Ok(Ty::Bool) }
                "split" => { if args.len() != 1 { return Err(err(arity_msg("string method 'split'", 1, args.len()))); } dot_str_arg(&args[0], env, ctx, "split()", line, col)?; Ok(Ty::Array(Box::new(Ty::String))) }
                "contains" => { if args.len() != 1 { return Err(err(arity_msg("string method 'contains'", 1, args.len()))); } dot_str_arg(&args[0], env, ctx, "contains()", line, col)?; Ok(Ty::Bool) }
                "starts_with" => { if args.len() != 1 { return Err(err(arity_msg("string method 'starts_with'", 1, args.len()))); } dot_str_arg(&args[0], env, ctx, "starts_with()", line, col)?; Ok(Ty::Bool) }
                "ends_with" => { if args.len() != 1 { return Err(err(arity_msg("string method 'ends_with'", 1, args.len()))); } dot_str_arg(&args[0], env, ctx, "ends_with()", line, col)?; Ok(Ty::Bool) }
                "index_of" => { if args.len() != 1 { return Err(err(arity_msg("string method 'index_of'", 1, args.len()))); } dot_str_arg(&args[0], env, ctx, "index_of()", line, col)?; Ok(Ty::I64) }
                "char_at" => { if args.len() != 1 { return Err(err(arity_msg("string method 'char_at'", 1, args.len()))); } dot_int_arg(&args[0], env, ctx, "char_at()", line, col)?; Ok(Ty::Option(Box::new(Ty::String))) }
                "replace" => { if args.len() != 2 { return Err(err(arity_msg("string method 'replace'", 2, args.len()))); } dot_str_arg(&args[0], env, ctx, "replace()", line, col)?; dot_str_arg(&args[1], env, ctx, "replace()", line, col)?; Ok(Ty::String) }
                "substring" => { if args.len() != 2 { return Err(err(arity_msg("string method 'substring'", 2, args.len()))); } dot_int_arg(&args[0], env, ctx, "substring()", line, col)?; dot_int_arg(&args[1], env, ctx, "substring()", line, col)?; Ok(Ty::String) }
                _ => Err(err(format!("string has no method '{}' (available string methods: len, trim, split, replace, contains, starts_with, ends_with, char_at, substring, index_of, parse_int, parse_float, is_empty)", method))),
            }
        }
        Ty::Array(_) => {
            match method {
                "len" => { if !args.is_empty() { return Err(err(arity_msg("array method 'len'", 0, args.len()))); } Ok(Ty::I64) }
                "push" => {
                    if args.len() != 1 { return Err(err(arity_msg("array method 'push'", 1, args.len()))); }
                    let elem_ty = dot_array_elem(target, env, ctx, "push", line, col)?;
                    let vt = infer_expr_ex(&args[0], env, ctx, Some(&elem_ty))?;
                    if !assignable(&vt, &elem_ty) { return Err(err(format!("push() type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&vt)))); }
                    Ok(Ty::Unit)
                }
                "pop" => {
                    if !args.is_empty() { return Err(err(arity_msg("array method 'pop'", 0, args.len()))); }
                    let elem_ty = dot_array_elem(target, env, ctx, "pop", line, col)?;
                    Ok(Ty::Option(Box::new(elem_ty)))
                }
                "is_empty" => { if !args.is_empty() { return Err(err(arity_msg("array method 'is_empty'", 0, args.len()))); } Ok(Ty::Bool) }
                "reverse" => {
                    if !args.is_empty() { return Err(err(arity_msg("array method 'reverse'", 0, args.len()))); }
                    dot_array_elem(target, env, ctx, "reverse", line, col)?;
                    Ok(Ty::Unit)
                }
                _ => Err(err(format!("array has no method '{}' (available array methods: len, push, pop, is_empty, reverse)", method))),
            }
        }
        Ty::Map(k, v) => {
            match method {
                "len" => { if !args.is_empty() { return Err(err(arity_msg("map method 'len'", 0, args.len()))); } Ok(Ty::I64) }
                "is_empty" => { if !args.is_empty() { return Err(err(arity_msg("map method 'is_empty'", 0, args.len()))); } Ok(Ty::Bool) }
                "keys" => { if !args.is_empty() { return Err(err(arity_msg("map method 'keys'", 0, args.len()))); } Ok(Ty::Array(k.clone())) }
                "values" => { if !args.is_empty() { return Err(err(arity_msg("map method 'values'", 0, args.len()))); } Ok(Ty::Array(v.clone())) }
                _ => Err(err(format!("map has no method '{}' (available map methods: len, is_empty, keys, values)", method))),
            }
        }
        other => Err(err(format!("cannot call method '{}' on {}: expected a struct, string or array value", method, ty_name(other)))),
    }
}

fn stmts_return_value(stmts: &[Stmt]) -> bool {
    for s in stmts {
        match s {
            Stmt::Return { value: Some(_), .. } => return true,
            Stmt::If { then_block, else_block, .. } => {
                if stmts_return_value(&then_block.stmts) { return true; }
                if let Some(eb) = else_block
                    && stmts_return_value(&eb.stmts) { return true; }
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::ForRange { body, .. } => {
                if stmts_return_value(&body.stmts) { return true; }
            }
            Stmt::Match { arms, .. } if arms.iter().any(|a| stmts_return_value(&a.body.stmts)) => return true,
            _ => {}
        }
    }
    false
}

fn infer_expr_ex(expr: &Expr, env: &mut Env, ctx: &CheckCtx, expected: Option<&Ty>) -> Result<Ty, MoroError> {
    let path = &ctx.path;
    let funcs = &ctx.funcs;
    let structs = &ctx.structs;
    match expr {
        Expr::Int(_, _, _) => Ok(Ty::I64),
        Expr::Float(_, _, _) => Ok(Ty::F64),
        Expr::Bool(_, _, _) => Ok(Ty::Bool),
        Expr::String(_, _, _) => Ok(Ty::String),
        Expr::InterpolatedString(parts, line, col) => {
            for p in parts {
                if let InterpPart::Expr(e) = p {
                    // Interpolation reads values without moving them.
                    let t = peek_expr_type(e, env, ctx)?;
                    if !matches!(t, Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::String) {
                        return Err(MoroError::type_err(
                            format!("string interpolation only supports i32/i64/f64/bool/string, got {}", ty_name(&t)),
                            Some(Span::new(path, *line, *col)),
                        ));
                    }
                }
            }
            Ok(Ty::String)
        },
        Expr::Ident(name, line, col) => {
            if let Some((t, _, moved)) = env.use_var(name) {
                if moved {
                    return Err(MoroError::type_err(moved_msg(name), Some(Span::new(path, *line, *col))));
                }
                return Ok(t);
            }
            if let Some(sig) = ctx.funcs.get(name) {
                return Ok(Ty::Fn(sig.params.clone(), Box::new(sig.ret.clone())));
            }
            Err(MoroError::type_err(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), Some(Span::new(path, *line, *col))))
        }
        Expr::SelfVal(line, col) => {
            if let Some(t) = &ctx.self_ty {
                // self is a variable in env; use_var handles move
                let (_, _, moved) = env.use_var("self").ok_or_else(|| MoroError::type_err("undefined 'self' (only available inside method bodies)", Some(Span::new(path, *line, *col))))?;
                if moved { return Err(MoroError::type_err(moved_msg("self"), Some(Span::new(path, *line, *col)))); }
                Ok(t.clone())
            } else {
                Err(MoroError::type_err("'self' is only available in methods", Some(Span::new(path, *line, *col))))
            }
        }
        Expr::Group(e) => infer_expr(e, env, ctx),
        Expr::Try { expr, line, col } => {
            let inner_ty = infer_expr(expr, env, ctx)?;
            try_result_type(&inner_ty, ctx, *line, *col)
        }
        Expr::IfExpr { cond, then_block, else_block, line, col } => {
            let ct = infer_expr(cond, env, ctx)?;
            if ct != Ty::Bool {
                return Err(MoroError::type_err(format!("if condition must be bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col))));
            }
            let snap_cond = env.snapshot();
            let tt = check_block_value_ty(then_block, env, ctx, &expected.cloned().unwrap_or_else(|| ctx.ret_ty.clone()))?;
            let snap_then = env.snapshot();
            env.restore(snap_cond.clone());
            let et = check_block_value_ty(else_block, env, ctx, &expected.cloned().unwrap_or_else(|| tt.clone()))?;
            let snap_else = env.snapshot();
            env.restore(snap_cond);
            env.merge_moved_from(&snap_then);
            env.merge_moved_from(&snap_else);
            match unify_branch_ty(&tt, &et) {
                Some(t) => Ok(t),
                None => Err(MoroError::type_err(format!("if branches have different types: {} and {} (both branches must produce the same type)", ty_name(&tt), ty_name(&et)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::Block { block, .. } => check_block_value_ty(block, env, ctx, &expected.cloned().unwrap_or_else(|| ctx.ret_ty.clone())),
        Expr::Array { elements, line, col } => {
            if elements.is_empty() {
                return match expected {
                    Some(Ty::Array(inner)) => Ok(Ty::Array(inner.clone())),
                    _ => Err(MoroError::type_err("cannot infer type of empty array; add a type annotation", Some(Span::new(path, *line, *col)))),
                };
            }
            let elem_expected = match expected { Some(Ty::Array(inner)) => Some(inner.as_ref()), _ => None };
            let mut elem_ty = infer_expr_ex(&elements[0], env, ctx, elem_expected)?;
            for e in elements.iter().skip(1) {
                let et = infer_expr_ex(e, env, ctx, elem_expected)?;
                if !assignable(&et, &elem_ty) && assignable(&elem_ty, &et) {
                    elem_ty = et;
                } else if !assignable(&et, &elem_ty) {
                    return Err(MoroError::type_err(format!("array element type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&et)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Array(Box::new(elem_ty)))
        }
        Expr::Index { target, index, line, col } => {
            let it = infer_expr(index, env, ctx)?;
            if !matches!(it, Ty::I32 | Ty::I64) {
                return Err(MoroError::type_err(format!("index must be an integer (i32 or i64), got {}", ty_name(&it)), Some(Span::new(path, *line, *col))));
            }
            let tt = peek_expr_type(target, env, ctx)?;
            match tt {
                Ty::Array(inner) => Ok(*inner),
                Ty::String => Ok(Ty::String),
                other => Err(MoroError::type_err(format!("cannot index into {}: expected an array or string", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::Field { target, field, line, col } => {
            let tt = match target.as_ref() {
                Expr::Ident(name, l2, c2) => {
                    let (t, _, moved) = env.lookup(name).ok_or_else(|| MoroError::type_err(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(moved_msg(name), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                Expr::SelfVal(l2, c2) => {
                    let (t, _, moved) = env.lookup("self").ok_or_else(|| MoroError::type_err("undefined 'self' (only available inside method bodies)", Some(Span::new(path, *l2, *c2))))?;
                    if moved { return Err(MoroError::type_err(moved_msg("self"), Some(Span::new(path, *l2, *c2)))); }
                    t
                }
                _ => infer_expr(target, env, ctx)?,
            };
            let (sname, targs) = match tt {
                Ty::Struct(n, a) => (n, a),
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            if ctx.enums.contains_key(&sname) {
                return Err(MoroError::type_err(format!("enum '{}' has no field '{}' (use match to access variant payload)", sname, field), Some(Span::new(path, *line, *col))));
            }
            let fields = structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| {
                    let avail: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
                    MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), Some(Span::new(path, *line, *col)))
                })?;
            // Reading a field clones non-copy values (like clone(field)):
            // all runtimes behave this way, so typecheck must agree.
            let ft = subst_ty(&ft, &subst_for_params(ctx.struct_params.get(&sname).map(|v| v.as_slice()).unwrap_or(&[]), &targs));
            Ok(ft)
        }
        Expr::EnumConstruct { enum_name, variant, type_args, fields, line, col } => {
            let variants = ctx.enums.get(enum_name).ok_or_else(|| {
                if structs.contains_key(enum_name) {
                    MoroError::type_err(format!("'{}' is a struct, not an enum", enum_name), Some(Span::new(path, *line, *col)))
                } else {
                    let mut avail: Vec<String> = ctx.enums.keys().cloned().collect();
                    avail.sort();
                    let avail_s = if avail.is_empty() { "none".to_string() } else { avail.join(", ") };
                    MoroError::type_err(format!("unknown enum '{}' (available enums: {})", enum_name, avail_s), Some(Span::new(path, *line, *col)))
                }
            })?;
            let payload = variants.iter().find(|(n, _)| n == variant).map(|(_, tys)| tys.clone())
                .ok_or_else(|| MoroError::type_err(format!("enum '{}' has no variant '{}' (available variants: {})", enum_name, variant, variants.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))?;
            let what = format!("variant '{}::{}'", enum_name, variant);
            if fields.len() != payload.len() {
                return Err(MoroError::type_err(arity_msg(&what, payload.len(), fields.len()), Some(Span::new(path, *line, *col))));
            }
            let params = ctx.enum_params.get(enum_name).cloned().unwrap_or_default();
            let mut map: HashMap<String, Ty> = HashMap::new();
            if !type_args.is_empty() {
                if type_args.len() != params.len() {
                    return Err(MoroError::type_err(format!("enum '{}' expects {} type argument(s), got {}", enum_name, params.len(), type_args.len()), Some(Span::new(path, *line, *col))));
                }
                for (p, ta) in params.iter().zip(type_args.iter()) {
                    map.insert(p.clone(), from_type_name_ctx(ta, &ctx.scope_params, &ctx.self_ty));
                }
            }
            if let Some(Ty::Struct(en, eargs)) = expected && en == enum_name {
                for (p, a) in params.iter().zip(eargs.iter()) { if !map.contains_key(p) { map.insert(p.clone(), a.clone()); } }
            }
            let mut checked: Vec<(Ty, Ty)> = Vec::new();
            for (i, (fv, ft)) in fields.iter().zip(payload.iter()).enumerate() {
                let cur_vec: Vec<(String, Ty)> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let exp = subst_ty(ft, &cur_vec);
                let vt = infer_expr_ex(fv, env, ctx, Some(&exp))?;
                if !infer_params(ft, &vt, &mut map, &params) {
                    return Err(MoroError::type_err(format!("type mismatch for variant '{}::{}' field {}: expected {}, got {}", enum_name, variant, i + 1, ty_name(&exp), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
                checked.push((ft.clone(), vt));
            }
            for p in &params {
                if !map.contains_key(p) {
                    return Err(MoroError::type_err(format!("cannot infer type parameter '{}' for enum '{}'", p, enum_name), Some(Span::new(path, *line, *col))));
                }
            }
            let final_vec: Vec<(String, Ty)> = params.iter().map(|p| (p.clone(), map[p].clone())).collect();
            for (i, (ft, vt)) in checked.iter().enumerate() {
                let sp = subst_ty(ft, &final_vec);
                if !assignable(vt, &sp) {
                    return Err(MoroError::type_err(format!("type mismatch for variant '{}::{}' field {}: expected {}, got {}", enum_name, variant, i + 1, ty_name(&sp), ty_name(vt)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Struct(enum_name.clone(), params.iter().map(|p| map[p].clone()).collect()))
        }
        Expr::StructLit { module, name, type_args, fields, line, col } => {
            let qname = if let Some(m) = module { format!("{}::{}", m, name) } else { name.clone() };
            let (resolved_name, def) = if let Some(d) = structs.get(&qname) {
                (qname.clone(), d.clone())
            } else if module.is_none() {
                if let Some(d) = structs.get(name) { (name.clone(), d.clone()) }
                else { return Err(MoroError::type_err(format!("unknown struct '{}'", name), Some(Span::new(path, *line, *col)))); }
            } else {
                return Err(MoroError::type_err(format!("unknown struct '{}'", qname), Some(Span::new(path, *line, *col))));
            };
            if ctx.enums.contains_key(&resolved_name) || ctx.enums.contains_key(name) {
                return Err(MoroError::type_err(format!("'{}' is an enum, not a struct (construct variants with '{}::Variant(...)')", resolved_name, resolved_name), Some(Span::new(path, *line, *col))));
            }
            let params = ctx.struct_params.get(&resolved_name).cloned().unwrap_or_default();
            let mut map: HashMap<String, Ty> = HashMap::new();
            if !type_args.is_empty() {
                if type_args.len() != params.len() {
                    return Err(MoroError::type_err(format!("struct '{}' expects {} type argument(s), got {}", resolved_name, params.len(), type_args.len()), Some(Span::new(path, *line, *col))));
                }
                for (p, ta) in params.iter().zip(type_args.iter()) {
                    map.insert(p.clone(), from_type_name_ctx(ta, &ctx.scope_params, &ctx.self_ty));
                }
            }
            let mut seen = HashMap::new();
            let mut checked: Vec<(String, Ty, Ty)> = Vec::new();
            for (fname, fval) in fields {
                if seen.insert(fname.clone(), true).is_some() {
                    return Err(MoroError::type_err(format!("duplicate field '{}' in struct literal", fname), Some(Span::new(path, *line, *col))));
                }
                let ft = def.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone())
                    .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", resolved_name, fname, def.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))?;
                let cur_vec: Vec<(String, Ty)> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let exp = subst_ty(&ft, &cur_vec);
                let vt = infer_expr_ex(fval, env, ctx, Some(&exp))?;
                if !infer_params(&ft, &vt, &mut map, &params) {
                    return Err(MoroError::type_err(format!("type mismatch for field '{}': expected {}, got {}", fname, ty_name(&exp), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
                checked.push((fname.clone(), ft.clone(), vt));
            }
            for (fname, _) in &def {
                if !seen.contains_key(fname) {
                    return Err(MoroError::type_err(format!("missing field '{}' in struct '{}' literal", fname, resolved_name), Some(Span::new(path, *line, *col))));
                }
            }
            for p in &params {
                if !map.contains_key(p) {
                    return Err(MoroError::type_err(format!("cannot infer type parameter '{}' for struct '{}'", p, resolved_name), Some(Span::new(path, *line, *col))));
                }
            }
            let final_vec: Vec<(String, Ty)> = params.iter().map(|p| (p.clone(), map[p].clone())).collect();
            for (fname, ft, vt) in &checked {
                let sp = subst_ty(ft, &final_vec);
                if !assignable(vt, &sp) {
                    return Err(MoroError::type_err(format!("type mismatch for field '{}': expected {}, got {}", fname, ty_name(&sp), ty_name(vt)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Struct(resolved_name.clone(), params.iter().map(|p| map[p].clone()).collect()))
        }
        Expr::Match { expr, arms, line, col } => {
            // Matching peeks at the scrutinee (pattern payloads are clones,
            // like field reads); the scrutinee variable stays usable.
            let st = peek_expr_type(expr, env, ctx)?;
            if arms.is_empty() {
                return Err(MoroError::type_err("match must have at least one arm", Some(Span::new(path, *line, *col))));
            }
            let mut has_wild = false;
            let mut has_some = false;
            let mut has_none = false;
            let mut has_ok = false;
            let mut has_err = false;
            let mut seen_ints: Vec<i64> = Vec::new();
            let mut seen_strs: Vec<String> = Vec::new();
            let mut seen_true = false;
            let mut seen_false = false;
            let mut covered_enum_variants: Vec<String> = Vec::new();
            let mut struct_catchall = false;
            let mut enum_field_arms: Vec<(String, Vec<Ty>, Vec<FieldCov>)> = Vec::new();
            let mut struct_field_arms: Vec<(Vec<Ty>, Vec<FieldCov>)> = Vec::new();
            let snap_before = env.snapshot();
            let mut arm_snaps = Vec::new();
            let mut out_ty: Option<Ty> = None;
            for arm in arms {
                env.restore(snap_before.clone());
                env.push();
                let cov_snap = (has_wild, has_some, has_none, has_ok, has_err, seen_ints.clone(), seen_strs.clone(), seen_true, seen_false, covered_enum_variants.clone(), struct_catchall, enum_field_arms.clone(), struct_field_arms.clone());
                match (&arm.pattern, &st) {
                    (Pattern::Wildcard(_, _), _) => {
                        if has_wild { return Err(MoroError::type_err("duplicate wildcard pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_wild = true;
                    }
                    (Pattern::None(_, _), Ty::Option(_)) => {
                        if has_none { return Err(MoroError::type_err("duplicate None pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_none = true;
                    }
                    (Pattern::Some(name, _, _), Ty::Option(inner)) => {
                        if has_some { return Err(MoroError::type_err("duplicate Some pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_some = true;
                        env.define(name.clone(), *inner.clone(), false);
                    }
                    (Pattern::Ok(name, _, _), Ty::Result(ok, _)) => {
                        if has_ok { return Err(MoroError::type_err("duplicate Ok pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_ok = true;
                        env.define(name.clone(), *ok.clone(), false);
                    }
                    (Pattern::Err(name, _, _), Ty::Result(_, err)) => {
                        if has_err { return Err(MoroError::type_err("duplicate Err pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_err = true;
                        env.define(name.clone(), *err.clone(), false);
                    }
                    (Pattern::Int(v, _, _), Ty::I32 | Ty::I64) => {
                        if seen_ints.contains(v) { return Err(MoroError::type_err("duplicate integer pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        seen_ints.push(*v);
                    }
                    (Pattern::Str(s, _, _), Ty::String) => {
                        if seen_strs.contains(s) { return Err(MoroError::type_err("duplicate string pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        seen_strs.push(s.clone());
                    }
                    (Pattern::Bool(b, _, _), Ty::Bool) => {
                        if *b && seen_true { return Err(MoroError::type_err("duplicate boolean pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        if !*b && seen_false { return Err(MoroError::type_err("duplicate boolean pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        if *b { seen_true = true; } else { seen_false = true; }
                    }
                    (Pattern::Bind(name, _, _), _) => {
                        if has_wild { return Err(MoroError::type_err("duplicate wildcard pattern", Some(Span::new(path, arm.line, arm.col)))); }
                        has_wild = true;
                        env.define(name.clone(), st.clone(), false);
                    }
                    (Pattern::Enum { enum_name, variant, fields, line: pl, col: pc }, Ty::Struct(tn, targs)) if (enum_name == tn || tn.ends_with(&format!("::{}", enum_name)) || enum_name.ends_with(&format!("::{}", tn))) && (ctx.enums.contains_key(enum_name) || ctx.enums.contains_key(tn)) => {
                        if covered_enum_variants.contains(variant) { return Err(MoroError::type_err(format!("duplicate variant '{}' pattern", variant), Some(Span::new(path, arm.line, arm.col)))); }
                        let (covers, payload, covs) = check_pattern_fields(fields, if ctx.enums.contains_key(tn) { tn.as_str() } else { enum_name.as_str() }, variant, targs, env, ctx, *pl, *pc)?;
                        enum_field_arms.push((variant.clone(), payload, covs));
                        if covers { covered_enum_variants.push(variant.clone()); }
                    }
                    (Pattern::Struct { name, fields, line: pl, col: pc }, Ty::Struct(tn, targs)) if name == tn && !ctx.enums.contains_key(name) => {
                        let (covers, ftys, fcovs) = check_struct_pattern_fields(fields, name, targs, env, ctx, *pl, *pc)?; struct_field_arms.push((ftys, fcovs));
                        if covers { if struct_catchall { return Err(MoroError::type_err("duplicate wildcard pattern".to_string(), Some(Span::new(path, *pl, *pc)))); } struct_catchall = true; }
                    }
                    (pat, _) => {
                        let pname = pattern_display(pat);
                        return Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pname, ty_name(&st)), Some(Span::new(path, arm.line, arm.col))));
                    }
                }
                if let Some(g) = &arm.guard {
                    let gt = infer_expr(g, env, ctx)?;
                    if gt != Ty::Bool { return Err(MoroError::type_err(format!("match guard must be bool, got {}", ty_name(&gt)), Some(Span::new(path, arm.line, arm.col)))); }
                    (has_wild, has_some, has_none, has_ok, has_err, seen_ints, seen_strs, seen_true, seen_false, covered_enum_variants, struct_catchall, enum_field_arms, struct_field_arms) = cov_snap;
                }
                let at = infer_expr_ex(&arm.body, env, ctx, out_ty.as_ref().or(expected))?;
                env.pop();
                if let Some(prev) = &out_ty {
                    if !assignable(&at, prev) && !assignable(prev, &at) {
                        return Err(MoroError::type_err(format!("match arm type mismatch: expected {}, got {}", ty_name(prev), ty_name(&at)), Some(Span::new(path, arm.line, arm.col))));
                    }
                    // normalize numeric if needed
                    if assignable(&at, prev) && !assignable(prev, &at) {
                        // keep prev
                    } else if assignable(prev, &at) && !assignable(&at, prev) {
                        out_ty = Some(at);
                    }
                } else {
                    out_ty = Some(at);
                }
                arm_snaps.push(env.snapshot());
            }
            let enum_exhaustive = match &st { Ty::Struct(n, _) => ctx.enums.get(n).map(|vs| vs.iter().all(|(v, _)| covered_enum_variants.contains(v) || variant_partition_covered(&enum_field_arms, v))).unwrap_or(false), _ => false };
            let exhaustive = has_wild || struct_catchall || struct_partition_covered(&struct_field_arms) || enum_exhaustive || (matches!(st, Ty::Option(_)) && has_some && has_none) || (matches!(st, Ty::Result(_, _)) && has_ok && has_err) || (matches!(st, Ty::Bool) && seen_true && seen_false);
            if !exhaustive {
                return Err(MoroError::type_err(format!("non-exhaustive match on {}", ty_name(&st)), Some(Span::new(path, *line, *col))));
            }
            env.restore(snap_before);
            for s in &arm_snaps { env.merge_moved_from(s); }
            Ok(out_ty.unwrap_or(Ty::Unit))
        }
        Expr::Unary { op, expr, line, col } => {
            let t = infer_expr(expr, env, ctx)?;
            match op {
                UnaryOp::Neg => if matches!(t, Ty::I32 | Ty::I64 | Ty::F64) { Ok(t) } else { Err(MoroError::type_err(format!("cannot negate {} (expected i32, i64 or f64)", ty_name(&t)), Some(Span::new(path, *line, *col)))) },
                UnaryOp::Not => if t == Ty::Bool { Ok(Ty::Bool) } else { Err(MoroError::type_err(format!("cannot apply '!' to {} (expected bool)", ty_name(&t)), Some(Span::new(path, *line, *col)))) },
            }
        }
        Expr::Binary { op, left, right, line, col } => {
            fn needs_expected(e: &Expr) -> bool {
                match e {
                    Expr::Call { module: None, callee, args, .. } if callee == "None" && args.is_empty() => true,
                    Expr::Call { module: None, callee, args, .. } if !args.is_empty() && (callee == "Ok" || callee == "Err") => true,
                    Expr::Call { module: None, callee, args, .. } if args.len() == 1 && callee == "Some" => needs_expected(&args[0]),
                    _ => false,
                }
            }
            let (l, r) = if matches!(op, BinaryOp::Eq | BinaryOp::NotEq) && needs_expected(left) && !needs_expected(right) {
                let r = peek_expr_type(right, env, ctx)?;
                let l = infer_expr_ex(left, env, ctx, Some(&r))?;
                (l, r)
            } else if matches!(op, BinaryOp::Eq | BinaryOp::NotEq) && needs_expected(right) && !needs_expected(left) {
                let l = peek_expr_type(left, env, ctx)?;
                let r = infer_expr_ex(right, env, ctx, Some(&l))?;
                (l, r)
            } else {
                // Binary reads clone operands (like field/index reads):
                // neither operand is moved by the operation itself.
                (peek_expr_type(left, env, ctx)?, peek_expr_type(right, env, ctx)?)
            };
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                    if matches!(l, Ty::I32 | Ty::I64) && matches!(r, Ty::I32 | Ty::I64) {
                        Ok(Ty::I64)
                    } else if is_numeric(&l) && is_numeric(&r) {
                        Ok(Ty::F64)
                    } else if (matches!(op, BinaryOp::Add) && l == Ty::String && r == Ty::String)
                        || (matches!(op, BinaryOp::Mul) && ((l == Ty::String && matches!(r, Ty::I32 | Ty::I64)) || (r == Ty::String && matches!(l, Ty::I32 | Ty::I64)))) {
                        Ok(Ty::String)
                    } else {
                        Err(MoroError::type_err(format!("invalid operands for arithmetic: {} and {} (expected i32/i64/f64, string + string, or string * int)", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col))))
                    }
                }
                BinaryOp::Eq | BinaryOp::NotEq => {
                    if l == r || (is_numeric(&l) && is_numeric(&r)) || assignable(&l, &r) || assignable(&r, &l) { Ok(Ty::Bool) }
                    else { Err(MoroError::type_err(format!("cannot compare {} and {} (expected operands of the same type)", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col)))) }
                }
                BinaryOp::Lt | BinaryOp::LtEq | BinaryOp::Gt | BinaryOp::GtEq => {
                    if (l == r && matches!(l, Ty::I32 | Ty::I64 | Ty::F64 | Ty::String)) || (is_numeric(&l) && is_numeric(&r)) { Ok(Ty::Bool) }
                    else { Err(MoroError::type_err(format!("cannot order {} and {} (expected both numeric or both string)", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col)))) }
                }
                BinaryOp::And | BinaryOp::Or => {
                    if l == Ty::Bool && r == Ty::Bool { Ok(Ty::Bool) }
                    else { Err(MoroError::type_err(format!("logical operators require bool operands, got {} and {}", ty_name(&l), ty_name(&r)), Some(Span::new(path, *line, *col)))) }
                }
            }
        }
        Expr::Call { module, callee, args, line, col } => {
            // User-defined functions shadow builtins with the same name.
            if module.is_none() {
                match env.lookup(callee) {
                    Some((Ty::Fn(params, ret), _, moved)) => {
                        if moved { return Err(MoroError::type_err(moved_msg(callee), Some(Span::new(path, *line, *col)))); }
                        if params.len() != args.len() { return Err(MoroError::type_err(arity_msg("function", params.len(), args.len()), Some(Span::new(path, *line, *col)))); }
                        let mut collected: Vec<String> = Vec::new();
                        for p in params.iter() { collect_params(p, &mut collected); }
                        collect_params(&ret, &mut collected);
                        collected.retain(|x| !ctx.scope_params.contains(x));
                        if !collected.is_empty() {
                            let __sig = FnSig { params: params.clone(), ret: (*ret).clone(), self_mutable: false, type_params: collected };
                            return check_generic_call_args(&__sig, args, 0, None, env, ctx, path, *line, *col, "function", expected);
                        }
                        for (a, p) in args.iter().zip(params.iter()) {
                            let at = infer_expr_ex(a, env, ctx, Some(p))?;
                            if !assignable(&at, p) { return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col)))); }
                        }
                        return Ok((*ret).clone());
                    }
                    Some((other, _, _)) => return Err(MoroError::type_err(format!("'{}' is not a function (got {})", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    None => {}
                }
            }
            if module.is_none() && !ctx.user_func_names.contains(callee.as_str()) {
                if callee == "print" {
                    for a in args { peek_expr_type(a, env, ctx)?; }
                    return Ok(Ty::Unit);
                }
                if callee == "len" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("len() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at { Ty::Array(_) | Ty::String | Ty::Map(_, _) => Ok(Ty::I64), other => Err(MoroError::type_err(format!("len() expects array or string, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "clone" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("clone() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return Ok(at);
                }
                if callee == "is_empty" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("is_empty() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at { Ty::Array(_) | Ty::String | Ty::Map(_, _) => Ok(Ty::Bool), other => Err(MoroError::type_err(format!("is_empty() expects array, string or map, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "push" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("push() expects 2 args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let elem_ty = match &args[0] {
                        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                            check_mutable_root(&args[0], env, ctx, "push")?;
                            let t = resolve_mut_field_base_ty(&args[0], env, ctx, *line, *col)?;
                            match t { Ty::Array(inner) => *inner, other => return Err(MoroError::type_err(format!("push() expects array, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) }
                        }
                        _ => return Err(MoroError::type_err("push() first argument must be a mutable array variable, field, or index path", Some(Span::new(path, *line, *col)))),
                    };
                    let vt = infer_expr_ex(&args[1], env, ctx, Some(&elem_ty))?;
                    if !assignable(&vt, &elem_ty) { return Err(MoroError::type_err(format!("push() type mismatch: expected {}, got {}", ty_name(&elem_ty), ty_name(&vt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Unit);
                }
                if callee == "pop" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("pop() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let elem_ty = match &args[0] {
                        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                            check_mutable_root(&args[0], env, ctx, "pop")?;
                            let t = resolve_mut_field_base_ty(&args[0], env, ctx, *line, *col)?;
                            match t { Ty::Array(inner) => *inner, other => return Err(MoroError::type_err(format!("pop() expects array, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) }
                        }
                        _ => return Err(MoroError::type_err("pop() first argument must be a mutable array variable, field, or index path", Some(Span::new(path, *line, *col)))),
                    };
                    return Ok(Ty::Option(Box::new(elem_ty)));
                }
                if callee == "map_new" {
                    if !args.is_empty() { return Err(MoroError::type_err(format!("map_new() expects no args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    return match expected {
                        Some(mt @ Ty::Map(_, _)) => Ok(mt.clone()),
                        _ => Err(MoroError::type_err("map_new() requires a Map type annotation (e.g. let m: Map[string, i64] = map_new();)".to_string(), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "map_insert" {
                    if args.len() != 3 { return Err(MoroError::type_err(format!("map_insert() expects 3 args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let (k_ty, v_ty) = match &args[0] {
                        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                            check_mutable_root(&args[0], env, ctx, "map_insert")?;
                            let t = resolve_mut_field_base_ty(&args[0], env, ctx, *line, *col)?;
                            match t { Ty::Map(k, v) => (*k, *v), other => return Err(MoroError::type_err(format!("map_insert() expects map, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) }
                        }
                        _ => return Err(MoroError::type_err("map_insert() first argument must be a mutable map variable, field, or index path".to_string(), Some(Span::new(path, *line, *col)))),
                    };
                    let kt = infer_expr_ex(&args[1], env, ctx, Some(&k_ty))?;
                    if !assignable(&kt, &k_ty) { return Err(MoroError::type_err(format!("map_insert() key type mismatch: expected {}, got {}", ty_name(&k_ty), ty_name(&kt)), Some(Span::new(path, *line, *col)))); }
                    let vt = infer_expr_ex(&args[2], env, ctx, Some(&v_ty))?;
                    if !assignable(&vt, &v_ty) { return Err(MoroError::type_err(format!("map_insert() type mismatch: expected {}, got {}", ty_name(&v_ty), ty_name(&vt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Unit);
                }
                if callee == "map_remove" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("{}() expects 2 args, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    check_mutable_root(&args[0], env, ctx, "map_remove")?;
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    let (k_ty, v_ty) = match at { Ty::Map(k, v) => (k, v), other => return Err(MoroError::type_err(format!("{}() expects map, got {}", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                    let kt = infer_expr_ex(&args[1], env, ctx, Some(&k_ty))?;
                    if !assignable(&kt, &k_ty) { return Err(MoroError::type_err(format!("{}() key type mismatch: expected {}, got {}", callee, ty_name(&k_ty), ty_name(&kt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Option(v_ty));
                }
                if callee == "map_get" || callee == "map_contains" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("{}() expects 2 args, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    let (k_ty, v_ty) = match at { Ty::Map(k, v) => (k, v), other => return Err(MoroError::type_err(format!("{}() expects map, got {}", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                    let kt = infer_expr_ex(&args[1], env, ctx, Some(&k_ty))?;
                    if !assignable(&kt, &k_ty) { return Err(MoroError::type_err(format!("{}() key type mismatch: expected {}, got {}", callee, ty_name(&k_ty), ty_name(&kt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(if callee == "map_contains" { Ty::Bool } else { Ty::Option(v_ty) });
                }
                if callee == "map_keys" || callee == "map_values" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("{}() expects 1 arg, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at { Ty::Map(k, v) => Ok(Ty::Array(if callee == "map_keys" { k } else { v })), other => Err(MoroError::type_err(format!("{}() expects map, got {}", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "sort" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("sort() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    match &args[0] {
                        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                            check_mutable_root(&args[0], env, ctx, "sort")?;
                            let t = resolve_mut_field_base_ty(&args[0], env, ctx, *line, *col)?;
                            let ok = matches!(&t, Ty::Array(inner) if matches!(**inner, Ty::I32 | Ty::I64 | Ty::F64 | Ty::String));
                            if !ok { return Err(MoroError::type_err(format!("sort() expects [i64], [f64] or [string] array, got {}", ty_name(&t)), Some(Span::new(path, *line, *col)))); }
                        }
                        _ => return Err(MoroError::type_err("sort() first argument must be a mutable array variable, field, or index path".to_string(), Some(Span::new(path, *line, *col)))),
                    }
                    return Ok(Ty::Unit);
                }
                if callee == "reverse" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("reverse() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    match &args[0] {
                        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                            check_mutable_root(&args[0], env, ctx, "reverse")?;
                            let t = resolve_mut_field_base_ty(&args[0], env, ctx, *line, *col)?;
                            if !matches!(t, Ty::Array(_)) { return Err(MoroError::type_err(format!("reverse() expects array, got {}", ty_name(&t)), Some(Span::new(path, *line, *col)))); }
                        }
                        _ => return Err(MoroError::type_err("reverse() first argument must be a mutable array variable, field, or index path".to_string(), Some(Span::new(path, *line, *col)))),
                    }
                    return Ok(Ty::Unit);
                }
                if callee == "is_some" || callee == "is_none" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("{}() expects 1 arg, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at { Ty::Option(_) => Ok(Ty::Bool), other => Err(MoroError::type_err(format!("{}() expects Option, got {}", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "is_ok" || callee == "is_err" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("{}() expects 1 arg, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at { Ty::Result(_, _) => Ok(Ty::Bool), other => Err(MoroError::type_err(format!("{}() expects Result, got {}", callee, ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "unwrap_or" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("unwrap_or() expects 2 args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let ot = infer_expr(&args[0], env, ctx)?;
                    return match ot {
                        Ty::Option(inner) => {
                            let dt = infer_expr_ex(&args[1], env, ctx, Some(&inner))?;
                            if !assignable(&dt, &inner) { return Err(MoroError::type_err(format!("unwrap_or() default type mismatch: expected {}, got {}", ty_name(&inner), ty_name(&dt)), Some(Span::new(path, *line, *col)))); }
                            Ok(*inner)
                        }
                        other => Err(MoroError::type_err(format!("unwrap_or() expects Option, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "ok_or" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("ok_or() expects 2 args (option, err), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let ot = infer_expr(&args[0], env, ctx)?;
                    return match ot {
                        Ty::Option(inner) => {
                            let expected_err = match expected { Some(Ty::Result(_, e)) => Some(e.as_ref()), _ => None };
                            let et = infer_expr_ex(&args[1], env, ctx, expected_err)?;
                            if let Some(exp_e) = expected_err
                                && !assignable(&et, exp_e) {
                                return Err(MoroError::type_err(format!("ok_or() err type mismatch: expected {}, got {}", ty_name(exp_e), ty_name(&et)), Some(Span::new(path, *line, *col))));
                            }
                            Ok(Ty::Result(inner, Box::new(et)))
                        }
                        other => Err(MoroError::type_err(format!("ok_or() expects Option, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "unwrap" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("unwrap() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    return match at {
                        Ty::Option(inner) => Ok(*inner),
                        Ty::Result(ok, _) => Ok(*ok),
                        other => Err(MoroError::type_err(format!("unwrap() expects Option or Result, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "expect" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("expect() expects 2 args (value, msg), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    let mt = peek_expr_type(&args[1], env, ctx)?;
                    if mt != Ty::String { return Err(MoroError::type_err(format!("expect() msg must be string, got {}", ty_name(&mt)), Some(Span::new(path, *line, *col)))); }
                    return match at {
                        Ty::Option(inner) => Ok(*inner),
                        Ty::Result(ok, _) => Ok(*ok),
                        other => Err(MoroError::type_err(format!("expect() expects Option or Result, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "read_file" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("read_file() expects 1 arg (path), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = peek_expr_type(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("read_file() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::String), Box::new(Ty::String)));
                }
                if callee == "write_file" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("write_file() expects 2 args (path, content), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = peek_expr_type(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("write_file() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    let ct = peek_expr_type(&args[1], env, ctx)?;
                    if ct != Ty::String { return Err(MoroError::type_err(format!("write_file() content must be string, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::Bool), Box::new(Ty::String)));
                }
                if callee == "file_exists" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("file_exists() expects 1 arg (path), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = peek_expr_type(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("file_exists() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Bool);
                }
                if callee == "args" {
                    if !args.is_empty() { return Err(MoroError::type_err(format!("args() expects no args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Array(Box::new(Ty::String)));
                }
                if callee == "env_get" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("env_get() expects 1 arg (name), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let nt = peek_expr_type(&args[0], env, ctx)?;
                    if nt != Ty::String { return Err(MoroError::type_err(format!("env_get() name must be string, got {}", ty_name(&nt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Option(Box::new(Ty::String)));
                }
                if callee == "read_line" {
                    if !args.is_empty() { return Err(MoroError::type_err(format!("read_line() expects no args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::String), Box::new(Ty::String)));
                }
                if callee == "exit" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("exit() expects 1 arg (code), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let ct = infer_expr(&args[0], env, ctx)?;
                    if ct != Ty::I32 && ct != Ty::I64 { return Err(MoroError::type_err(format!("exit() code must be i32/i64, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Unit);
                }
                if callee == "panic" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("panic() expects 1 arg (msg), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let mt = peek_expr_type(&args[0], env, ctx)?;
                    if mt != Ty::String { return Err(MoroError::type_err(format!("panic() message must be string, got {}", ty_name(&mt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Unit);
                }
                if callee == "assert" {
                    if args.len() != 1 && args.len() != 2 { return Err(MoroError::type_err(format!("assert() expects 1 or 2 args (cond, msg?), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let ct = peek_expr_type(&args[0], env, ctx)?;
                    if ct != Ty::Bool { return Err(MoroError::type_err(format!("assert() condition must be bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col)))); }
                    if args.len() == 2 {
                        let mt = peek_expr_type(&args[1], env, ctx)?;
                        if mt != Ty::String { return Err(MoroError::type_err(format!("assert() message must be string, got {}", ty_name(&mt)), Some(Span::new(path, *line, *col)))); }
                    }
                    return Ok(Ty::Unit);
                }
                if callee == "abs" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("abs() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    return match at {
                        Ty::I32 => Ok(Ty::I32),
                        Ty::I64 => Ok(Ty::I64),
                        Ty::F64 => Ok(Ty::F64),
                        other => Err(MoroError::type_err(format!("abs() expects i32, i64 or f64, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "sqrt" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("sqrt() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    return match at { Ty::I32 | Ty::I64 | Ty::F64 => Ok(Ty::F64), other => Err(MoroError::type_err(format!("sqrt() expects i32, i64 or f64, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))) };
                }
                if callee == "min" || callee == "max" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("{}() expects 2 args, got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    let bt = infer_expr(&args[1], env, ctx)?;
                    return match (at, bt) {
                        (Ty::I32, Ty::I32) => Ok(Ty::I32),
                        (Ty::I64, Ty::I64) => Ok(Ty::I64),
                        (Ty::F64, Ty::F64) | (Ty::F64, Ty::I32) | (Ty::F64, Ty::I64) | (Ty::I32, Ty::F64) | (Ty::I64, Ty::F64) => Ok(Ty::F64),
                        (a, b) => Err(MoroError::type_err(format!("{}() expects two numbers (i32, i64 or f64; same kind unless one is f64), got {} and {}", callee, ty_name(&a), ty_name(&b)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "clamp" {
                    if args.len() != 3 { return Err(MoroError::type_err(format!("clamp() expects 3 args (x, lo, hi), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let xt = infer_expr(&args[0], env, ctx)?;
                    let lt = infer_expr(&args[1], env, ctx)?;
                    let ht = infer_expr(&args[2], env, ctx)?;
                    if xt == Ty::I32 && lt == Ty::I32 && ht == Ty::I32 { return Ok(Ty::I32); }
                    if xt == Ty::I64 && lt == Ty::I64 && ht == Ty::I64 { return Ok(Ty::I64); }
                    if is_numeric(&xt) && is_numeric(&lt) && is_numeric(&ht) && (xt == Ty::F64 || lt == Ty::F64 || ht == Ty::F64) { return Ok(Ty::F64); }
                    return Err(MoroError::type_err(format!("clamp() expects three numbers of the same kind (i32, i64 or f64), got {}, {}, {}", ty_name(&xt), ty_name(&lt), ty_name(&ht)), Some(Span::new(path, *line, *col))));
                }
                if callee == "sign" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("sign() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = infer_expr(&args[0], env, ctx)?;
                    return match at {
                        Ty::I32 => Ok(Ty::I32),
                        Ty::I64 => Ok(Ty::I64),
                        Ty::F64 => Ok(Ty::F64),
                        other => Err(MoroError::type_err(format!("sign() expects i32, i64 or f64, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "pow" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("pow() expects 2 args (base, exp), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let bt = infer_expr(&args[0], env, ctx)?;
                    let et = infer_expr(&args[1], env, ctx)?;
                    return match (bt, et) {
                        (Ty::I32, Ty::I32) => Ok(Ty::I32),
                        (Ty::I64, Ty::I64) => Ok(Ty::I64),
                        (a,b) => Err(MoroError::type_err(format!("pow() expects two i32 or two i64, got {} and {}", ty_name(&a), ty_name(&b)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "to_string" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("to_string() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let at = peek_expr_type(&args[0], env, ctx)?;
                    return match at {
                        Ty::I32 | Ty::I64 | Ty::F64 | Ty::Bool | Ty::String => Ok(Ty::String),
                        other => Err(MoroError::type_err(format!("to_string() only supports i32/i64/f64/bool/string, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "contains" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("contains() expects 2 args (s, sub), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let nt = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("contains() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if nt != Ty::String { return Err(MoroError::type_err(format!("contains() expects string as 2nd arg, got {}", ty_name(&nt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Bool);
                }
                if callee == "starts_with" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("starts_with() expects 2 args (s, prefix), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let pt = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("starts_with() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if pt != Ty::String { return Err(MoroError::type_err(format!("starts_with() expects string as 2nd arg, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Bool);
                }
                if callee == "ends_with" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("ends_with() expects 2 args (s, suffix), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let pt = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("ends_with() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if pt != Ty::String { return Err(MoroError::type_err(format!("ends_with() expects string as 2nd arg, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Bool);
                }
                if callee == "trim" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("trim() expects 1 arg (s), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("trim() expects string, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::String);
                }
                if callee == "to_upper" || callee == "to_lower" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("{}() expects 1 arg (s), got {}", callee, args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("{}() expects string, got {}", callee, ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::String);
                }
                if callee == "repeat" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("repeat() expects 2 args (s, n), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let nt = infer_expr_ex(&args[1], env, ctx, None)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("repeat() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if !matches!(nt, Ty::I32 | Ty::I64) { return Err(MoroError::type_err(format!("repeat() expects integer count, got {}", ty_name(&nt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::String);
                }
                if callee == "replace" {
                    if args.len() != 3 { return Err(MoroError::type_err(format!("replace() expects 3 args (s, from, to), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let ft = peek_expr_type(&args[1], env, ctx)?;
                    let tt = peek_expr_type(&args[2], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("replace() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if ft != Ty::String { return Err(MoroError::type_err(format!("replace() expects string as 2nd arg, got {}", ty_name(&ft)), Some(Span::new(path, *line, *col)))); }
                    if tt != Ty::String { return Err(MoroError::type_err(format!("replace() expects string as 3rd arg, got {}", ty_name(&tt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::String);
                }
                if callee == "split" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("split() expects 2 args (s, sep), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let pt = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("split() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if pt != Ty::String { return Err(MoroError::type_err(format!("split() expects string as 2nd arg, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Array(Box::new(Ty::String)));
                }
                if callee == "join" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("join() expects 2 args (arr, sep), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    // join only reads the array; peek it (array literals still
                    // need the expected element type for empty arrays).
                    let join_expected = Some(&Ty::Array(Box::new(Ty::String)));
                    let at = match &args[0] {
                        Expr::Array { .. } => infer_expr_ex(&args[0], env, ctx, join_expected)?,
                        Expr::Group(inner) if matches!(&**inner, Expr::Array { .. }) => infer_expr_ex(&args[0], env, ctx, join_expected)?,
                        _ => peek_expr_type(&args[0], env, ctx)?,
                    };
                    let st = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("join() expects string as 2nd arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    match at {
                        Ty::Array(inner) if *inner == Ty::String => return Ok(Ty::String),
                        other => return Err(MoroError::type_err(format!("join() expects [string] as 1st arg, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    }
                }
                if callee == "char_at" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("char_at() expects 2 args (s, index), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let it = infer_expr_ex(&args[1], env, ctx, None)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("char_at() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if !matches!(it, Ty::I32 | Ty::I64) { return Err(MoroError::type_err(format!("char_at() expects integer index, got {}", ty_name(&it)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Option(Box::new(Ty::String)));
                }
                if callee == "substring" {
                    if args.len() != 3 { return Err(MoroError::type_err(format!("substring() expects 3 args (s, start, len), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let a = infer_expr_ex(&args[1], env, ctx, None)?;
                    let b = infer_expr_ex(&args[2], env, ctx, None)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("substring() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if !matches!(a, Ty::I32 | Ty::I64) { return Err(MoroError::type_err(format!("substring() expects integer start, got {}", ty_name(&a)), Some(Span::new(path, *line, *col)))); }
                    if !matches!(b, Ty::I32 | Ty::I64) { return Err(MoroError::type_err(format!("substring() expects integer len, got {}", ty_name(&b)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::String);
                }
                if callee == "index_of" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("index_of() expects 2 args (s, needle), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    let nt = peek_expr_type(&args[1], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("index_of() expects string as 1st arg, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    if nt != Ty::String { return Err(MoroError::type_err(format!("index_of() expects string as 2nd arg, got {}", ty_name(&nt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::I64);
                }
                if callee == "parse_int" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("parse_int() expects 1 arg (s), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("parse_int() expects string, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::I64), Box::new(Ty::String)));
                }
                if callee == "parse_float" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("parse_float() expects 1 arg (s), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let st = peek_expr_type(&args[0], env, ctx)?;
                    if st != Ty::String { return Err(MoroError::type_err(format!("parse_float() expects string, got {}", ty_name(&st)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::F64), Box::new(Ty::String)));
                }
                if callee == "Some" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("Some() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let inner_expected = match expected { Some(Ty::Option(inner)) => Some(inner.as_ref()), _ => None };
                    let it = infer_expr_ex(&args[0], env, ctx, inner_expected)?;
                    return Ok(Ty::Option(Box::new(it)));
                }
                if callee == "None" {
                    if !args.is_empty() { return Err(MoroError::type_err(format!("None expects no args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    return match expected { Some(Ty::Option(inner)) => Ok(Ty::Option(inner.clone())), _ => Err(MoroError::type_err("cannot infer type for None; add type annotation like Option[i32]", Some(Span::new(path, *line, *col)))) };
                }
                if callee == "Ok" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("Ok() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let (ok_exp, err_exp) = match expected { Some(Ty::Result(ok, err)) => (Some(ok.as_ref()), Some(err.as_ref())), _ => (None, None) };
                    let ot = infer_expr_ex(&args[0], env, ctx, ok_exp)?;
                    let et = match err_exp { Some(e) => e.clone(), None => return Err(MoroError::type_err("cannot infer Result error type for Ok(); add type annotation like Result[i32, string]", Some(Span::new(path, *line, *col)))) };
                    return Ok(Ty::Result(Box::new(ot), Box::new(et)));
                }
                if callee == "Err" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("Err() expects 1 arg, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let (ok_exp, err_exp) = match expected { Some(Ty::Result(ok, err)) => (Some(ok.as_ref()), Some(err.as_ref())), _ => (None, None) };
                    let et = infer_expr_ex(&args[0], env, ctx, err_exp)?;
                    let ot = match ok_exp { Some(o) => o.clone(), None => return Err(MoroError::type_err("cannot infer Result ok type for Err(); add type annotation like Result[i32, string]", Some(Span::new(path, *line, *col)))) };
                    return Ok(Ty::Result(Box::new(ot), Box::new(et)));
                }
            }
            let lookup_name = if let Some(m) = module { format!("{}::{}", m, callee) } else { callee.clone() };
            let sig = funcs.get(&lookup_name).ok_or_else(|| {
                let mut avail: Vec<&String> = funcs.keys().filter(|k| !k.contains("::")).collect();
                avail.sort();
                MoroError::type_err(format!("unknown function '{}' (available functions: {})", lookup_name, avail.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col)))
            })?;
            if sig.params.len() != args.len() { return Err(MoroError::type_err(arity_msg(&format!("function '{}'", lookup_name), sig.params.len(), args.len()), Some(Span::new(path, *line, *col)))); }
            check_generic_call_args(sig, args, 0, ctx.func_borrowed.get(&lookup_name).map(|v| v.as_slice()), env, ctx, path, *line, *col, &format!("function '{}'", lookup_name), expected)
        }
        Expr::Lambda { params, ret_ty, body, line, col } => {
            for p in params {
                validate_type_name(&p.ty, &ctx.structs, &ctx.struct_params, &ctx.enum_params, &ctx.scope_params, path, *line, *col)?;
            }
            if let Some(rt) = ret_ty {
                validate_type_name(rt, &ctx.structs, &ctx.struct_params, &ctx.enum_params, &ctx.scope_params, path, *line, *col)?;
            }
            let mut lenv = Env { scopes: env.snapshot() };
            let mut param_tys: Vec<Ty> = Vec::new();
            for p in params {
                let ty = from_type_name_ctx(&p.ty, &ctx.scope_params, &ctx.self_ty);
                lenv.define(p.name.clone(), ty.clone(), p.mutable);
                param_tys.push(ty);
            }
            let ret = match ret_ty {
                None => Ty::Unit,
                Some(t) => from_type_name_ctx(t, &ctx.scope_params, &ctx.self_ty),
            };
            if ret_ty.is_none() && stmts_return_value(body) {
                return Err(MoroError::type_err("lambda returning a value requires a return type annotation (e.g. fn(x: i32) -> i32 { ... })".to_string(), Some(Span::new(path, *line, *col))));
            }
            let lctx = CheckCtx {
                user_func_names: ctx.user_func_names.clone(),
                funcs: ctx.funcs.clone(),
                structs: ctx.structs.clone(),
                enums: ctx.enums.clone(),
                methods: ctx.methods.clone(),
                struct_params: ctx.struct_params.clone(),
                enum_params: ctx.enum_params.clone(),
                scope_params: ctx.scope_params.clone(),
                module_aliases: ctx.module_aliases.clone(),
                func_borrowed: ctx.func_borrowed.clone(),
                method_borrowed: ctx.method_borrowed.clone(),
                self_ty: ctx.self_ty.clone(),
                path: ctx.path.clone(),
                ret_ty: ret.clone(),
            };
            let saw_return = check_block(&Block { stmts: body.clone() }, &mut lenv, &lctx, &ret, 0)?;
            if ret != Ty::Unit && !saw_return {
                return Err(MoroError::type_err("lambda may not return a value on all paths".to_string(), Some(Span::new(path, *line, *col))));
            }
            Ok(Ty::Fn(param_tys, Box::new(ret)))
        }
        Expr::Invoke { callee, args, line, col } => {
            let callee_ty = peek_expr_type(callee, env, ctx)?;
            match callee_ty {
                Ty::Fn(params, ret) => {
                    if params.len() != args.len() {
                        return Err(MoroError::type_err(arity_msg("function", params.len(), args.len()), Some(Span::new(path, *line, *col))));
                    }
                    let mut collected: Vec<String> = Vec::new();
                    for p in params.iter() { collect_params(p, &mut collected); }
                    collect_params(&ret, &mut collected);
                    collected.retain(|x| !ctx.scope_params.contains(x));
                    if !collected.is_empty() {
                        let __sig = FnSig { params: params.clone(), ret: (*ret).clone(), self_mutable: false, type_params: collected };
                        return check_generic_call_args(&__sig, args, 0, None, env, ctx, path, *line, *col, "function", expected);
                    }
                    for (a, p) in args.iter().zip(params.iter()) {
                        let at = infer_expr_ex(a, env, ctx, Some(p))?;
                        if !assignable(&at, p) {
                            return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col))));
                        }
                    }
                    Ok((*ret).clone())
                }
                other => Err(MoroError::type_err(format!("cannot call non-function value of type {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::MethodCall { target, method, args, line, col } => {
            // module function call: module.fn(...)
            if let Expr::Ident(name, _, _) = target.as_ref() {
                if ctx.module_aliases.contains(name) {
                    let lookup = format!("{}::{}", name, method);
                    let sig = funcs.get(&lookup).ok_or_else(|| MoroError::type_err(format!("undefined function '{}'", lookup), Some(Span::new(path, *line, *col))))?.clone();
                    if sig.params.len() != args.len() { return Err(MoroError::type_err(arity_msg(&format!("function '{}'", lookup), sig.params.len(), args.len()), Some(Span::new(path, *line, *col)))); }
                    return check_generic_call_args(&sig, args, 0, ctx.func_borrowed.get(&lookup).map(|v| v.as_slice()), env, ctx, path, *line, *col, &format!("function '{}'", lookup), expected);
                }
                // static method call: Type.method(...)
                if (ctx.structs.contains_key(name) || ctx.methods.contains_key(name))
                    && let Some(msig) = ctx.methods.get(name).and_then(|m| m.get(method)).cloned() {
                    let has_self = msig.params.first().map(|p| matches!(p, Ty::Struct(n, _) if n == name)).unwrap_or(false);
                    if has_self { return Err(MoroError::type_err(format!("method '{}.{}' requires self: call it on an instance", name, method), Some(Span::new(path, *line, *col)))); }
                    let expected_args = msig.params.len();
                    if expected_args != args.len() { return Err(MoroError::type_err(arity_msg(&format!("method '{}.{}'", name, method), expected_args, args.len()), Some(Span::new(path, *line, *col)))); }
                    let offset = msig.params.len() - expected_args;
                    return check_generic_call_args(&msig, args, offset, ctx.method_borrowed.get(&(name.clone(), method.to_string())).and_then(|v| v.get(offset..)), env, ctx, path, *line, *col, &format!("method '{}.{}'", name, method), expected);
                }
            }
            // Peek at the receiver type first so we can decide whether the
            // method consumes it: `mut self` methods move the receiver,
            // plain `self` methods only borrow (peek) it.
            let tt = peek_expr_type(target, env, ctx)?;
            if method == "clone" && args.is_empty() {
                let has_user_clone = matches!(&tt, Ty::Struct(n, _) if ctx.methods.get(n).map(|m| m.contains_key("clone")).unwrap_or(false));
                if !has_user_clone { return Ok(tt); }
            }
            if matches!(tt, Ty::String | Ty::Array(_) | Ty::Map(_, _)) {
                return check_dot_method(&tt, target, method, args, env, ctx, Span::new(path, *line, *col));
            }
            let (sname, targs) = match &tt { Ty::Struct(n, a) => (n.clone(), a.clone()), other => return Err(MoroError::type_err(format!("cannot call method on {}", ty_name(other)), Some(Span::new(path, *line, *col)))) };
            let sig = ctx.methods.get(&sname).and_then(|m| m.get(method)).ok_or_else(|| {
                let mut avail: Vec<&String> = ctx.methods.get(&sname).map(|m| m.keys().collect()).unwrap_or_default();
                avail.sort();
                let hint = if avail.is_empty() { String::new() } else { format!(" (available methods: {})", avail.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) };
                MoroError::type_err(format!("unknown method '{}.{}'{}", sname, method, hint), Some(Span::new(path, *line, *col)))
            })?.clone();
            let self_borrowed_entry = ctx.method_borrowed.get(&(sname.clone(), method.to_string())).map(|v| v.first().copied().unwrap_or(false));
            if sig.self_mutable || self_borrowed_entry == Some(false) {
                infer_expr(target, env, ctx)?;
            }
            let has_self = sig.params.first().map(|p| matches!(p, Ty::Struct(n, _) if n == &sname)).unwrap_or(false);
            let expected_args = if has_self { sig.params.len() - 1 } else { sig.params.len() };
            if expected_args != args.len() { return Err(MoroError::type_err(arity_msg(&format!("method '{}.{}'", sname, method), expected_args, args.len()), Some(Span::new(path, *line, *col)))); }
            let offset = sig.params.len() - expected_args;
            let owner_params: &[String] = ctx.struct_params.get(&sname).or_else(|| ctx.enum_params.get(&sname)).map(|v| v.as_slice()).unwrap_or(&[]);
            let receiver_subst = subst_for_params(owner_params, &targs);
            let sig = FnSig { params: sig.params.iter().map(|p| subst_ty(p, &receiver_subst)).collect(), ret: subst_ty(&sig.ret, &receiver_subst), self_mutable: sig.self_mutable, type_params: sig.type_params.clone() };
            check_generic_call_args(&sig, args, offset, ctx.method_borrowed.get(&(sname.clone(), method.to_string())).and_then(|v| v.get(offset..)), env, ctx, path, *line, *col, &format!("method '{}.{}'", sname, method), expected)
        }
    }
}
