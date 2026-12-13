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
    Struct(String),
    Fn(Vec<Ty>, Box<Ty>),
}

fn from_type_name(t: &TypeName) -> Ty {
    match t {
        TypeName::I32 => Ty::I32,
        TypeName::I64 => Ty::I64,
        TypeName::F64 => Ty::F64,
        TypeName::Bool => Ty::Bool,
        TypeName::String => Ty::String,
        TypeName::Unit => Ty::Unit,
        TypeName::SelfType => Ty::Struct("Self".into()),
        TypeName::Array(inner) => Ty::Array(Box::new(from_type_name(inner))),
        TypeName::Option(inner) => Ty::Option(Box::new(from_type_name(inner))),
        TypeName::Result(ok, err) => Ty::Result(Box::new(from_type_name(ok)), Box::new(from_type_name(err))),
        TypeName::Map(k, v) => Ty::Map(Box::new(from_type_name(k)), Box::new(from_type_name(v))),
        TypeName::Fn(args, ret) => Ty::Fn(args.iter().map(from_type_name).collect(), Box::new(from_type_name(ret))),
        TypeName::Named(name) => Ty::Struct(name.clone()),
        TypeName::Qualified { module, name } => Ty::Struct(format!("{}::{}", module, name)),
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
        Ty::Struct(name) => name.clone(),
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
}

fn sig_self_mutable(f: &Function) -> bool {
    f.params.first().map(|p| p.name == "self" && p.mutable).unwrap_or(false)
}

fn moved_msg(name: &str) -> String {
    format!("use of moved value '{}' (value was moved earlier; reassign it, or clone() it before moving)", name)
}

fn available_types_hint(structs: &HashMap<String, Vec<(String, Ty)>>) -> String {
    let mut names: Vec<&String> = structs.keys().collect();
    names.sort();
    if names.is_empty() {
        " (no types declared)".to_string()
    } else {
        format!(" (available types: {})", names.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))
    }
}

fn validate_type_name(t: &TypeName, structs: &HashMap<String, Vec<(String, Ty)>>, path: &str, line: usize, col: usize) -> Result<(), MoroError> {
    match t {
        TypeName::Array(inner) | TypeName::Option(inner) => validate_type_name(inner, structs, path, line, col),
        TypeName::Result(ok, err) => {
            validate_type_name(ok, structs, path, line, col)?;
            validate_type_name(err, structs, path, line, col)
        }
        TypeName::Map(k, v) => {
            if !matches!(**k, TypeName::String | TypeName::I32 | TypeName::I64) {
                return Err(MoroError::type_err(format!("Map key type must be string, i32 or i64, got {}", ty_name(&from_type_name(k))), Some(Span::new(path, line, col))));
            }
            validate_type_name(k, structs, path, line, col)?;
            validate_type_name(v, structs, path, line, col)
        }
        TypeName::Named(name) => {
            if name == "Self" || structs.contains_key(name) {
                Ok(())
            } else {
                Err(MoroError::type_err(format!("unknown struct '{}'{}", name, available_types_hint(structs)), Some(Span::new(path, line, col))))
            }
        }
        TypeName::Qualified { module, name } => {
            let q = format!("{}::{}", module, name);
            if structs.contains_key(&q) {
                Ok(())
            } else {
                Err(MoroError::type_err(format!("unknown struct '{}'{}", q, available_types_hint(structs)), Some(Span::new(path, line, col))))
            }
        }
        _ => Ok(()),
    }
}

fn arity_msg(what: &str, expected: usize, got: usize) -> String {
    let noun = if expected == 1 { "argument" } else { "arguments" };
    format!("{} expects {} {}, got {}", what, expected, noun, got)
}

pub fn check(program: &Program, path: &str) -> Result<(), MoroError> {
    check_with_modules(program, path, &HashMap::new())
}

pub(crate) fn build_ctx(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<CheckCtx, MoroError> {
    let mut structs: HashMap<String, Vec<(String, Ty)>> = HashMap::new();
    let mut methods: HashMap<String, HashMap<String, FnSig>> = HashMap::new(); // Type -> method -> sig
    let mut funcs: HashMap<String, FnSig> = HashMap::new();
    funcs.insert("print".into(), FnSig { params: vec![], ret: Ty::Unit, self_mutable: false });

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

    // collect local structs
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
        let mut variants = Vec::new();
        let mut seen_variants = HashMap::new();
        for v in &e.variants {
            if seen_variants.insert(v.name.clone(), true).is_some() {
                return Err(MoroError::type_err(format!("duplicate variant '{}' in enum '{}'", v.name, e.name), Some(Span::new(path, e.line, e.col))));
            }
            variants.push((v.name.clone(), v.fields.iter().map(from_type_name).collect::<Vec<_>>()));
        }
        enums.insert(e.name.clone(), variants);
        structs.insert(e.name.clone(), vec![]);
    }
    // collect imported pub structs as qualified aliases
    for (alias, mp) in &module_aliases {
        for s in &mp.structs {
            if s.is_pub {
                let qname = format!("{}::{}", alias, s.name);
                let mut fields = Vec::new();
                for f in &s.fields { fields.push((f.name.clone(), from_type_name(&f.ty))); }
                structs.insert(qname.clone(), fields.clone());
                structs.entry(s.name.clone()).or_insert(fields);
            }
        }
    }

    // validate field types now that all struct names are known
    for s in &program.structs {
        for f in &s.fields {
            validate_type_name(&f.ty, &structs, path, s.line, s.col)?;
        }
    }
    // validate enum payload types (enum names already in `structs` as placeholders)
    for e in &program.enums {
        for v in &e.variants {
            for f in &v.fields {
                validate_type_name(f, &structs, path, e.line, e.col)?;
            }
        }
    }

    // collect functions
    let mut user_func_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    for f in &program.functions {
        if !user_func_names.insert(f.name.clone()) {
            return Err(MoroError::type_err(format!("duplicate function '{}'", f.name), Some(Span::new(path, f.line, f.col))));
        }
        for p in &f.params {
            validate_type_name(&p.ty, &structs, path, f.line, f.col)?;
        }
        if let Some(rt) = &f.return_type {
            validate_type_name(rt, &structs, path, f.line, f.col)?;
        }
        let params = f.params.iter().map(|p| from_type_name(&p.ty)).collect::<Vec<_>>();
        let ret = f.return_type.as_ref().map(from_type_name).unwrap_or(Ty::Unit);
        funcs.insert(f.name.clone(), FnSig { params, ret, self_mutable: false });
    }
    // methods from class/struct bodies
    for s in &program.structs {
        let m = methods.entry(s.name.clone()).or_default();
        for f in &s.methods {
            if m.contains_key(&f.name) {
                return Err(MoroError::type_err(format!("duplicate method '{}.{}'", s.name, f.name), Some(Span::new(path, f.line, f.col))));
            }
            for p in &f.params {
                validate_type_name(&p.ty, &structs, path, f.line, f.col)?;
            }
            if let Some(rt) = &f.return_type {
                validate_type_name(rt, &structs, path, f.line, f.col)?;
            }
            let params = f.params.iter().map(|p| from_type_name(&p.ty)).collect::<Vec<_>>();
            let ret = resolve_self_type(&f.return_type, &s.name);
            m.insert(f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f) });
        }
    }
    // impl methods
    for im in &program.impls {
        let known = structs.contains_key(&im.name)
            || module_aliases.values().any(|mp| mp.structs.iter().any(|s| s.name == im.name));
        if !known {
            return Err(MoroError::type_err(format!("unknown impl target '{}'", im.name), Some(Span::new(path, im.line, im.col))));
        }
        let m = methods.entry(im.name.clone()).or_default();
        for f in &im.methods {
            if m.contains_key(&f.name) {
                return Err(MoroError::type_err(format!("duplicate method '{}.{}'", im.name, f.name), Some(Span::new(path, f.line, f.col))));
            }
            for p in &f.params {
                validate_type_name(&p.ty, &structs, path, f.line, f.col)?;
            }
            if let Some(rt) = &f.return_type {
                validate_type_name(rt, &structs, path, f.line, f.col)?;
            }
            let params = f.params.iter().map(|p| from_type_name(&p.ty)).collect::<Vec<_>>();
            let ret = f.return_type.as_ref().map(|t| resolve_self_type(&Some(t.clone()), &im.name)).unwrap_or(Ty::Unit);
            m.insert(f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f) });
        }
    }
    // imported module pub functions and methods
    for (alias, mp) in &module_aliases {
        for f in &mp.functions {
            if f.is_pub {
                let params = f.params.iter().map(|p| from_type_name(&p.ty)).collect::<Vec<_>>();
                let ret = f.return_type.as_ref().map(from_type_name).unwrap_or(Ty::Unit);
                funcs.insert(format!("{}::{}", alias, f.name), FnSig { params, ret, self_mutable: false });
            }
        }
        for s in &mp.structs {
            if s.is_pub {
                let qname = format!("{}::{}", alias, s.name);
                let mut sigs: Vec<(String, FnSig)> = Vec::new();
                for f in s.methods.iter().chain(mp.impls.iter().filter(|im| im.name == s.name).flat_map(|im| im.methods.iter())) {
                    if f.is_pub {
                        let params = f.params.iter().map(|p| {
                            let mut ty = from_type_name(&p.ty);
                            if p.name == "self"
                                && let Ty::Struct(n) = &ty
                                && (n == &s.name || n == "Self") {
                                ty = Ty::Struct(qname.clone());
                            }
                            ty
                        }).collect::<Vec<_>>();
                        let ret = f.return_type.as_ref().map(|t| {
                            let rt = resolve_self_type(&Some(t.clone()), &qname);
                            // also resolve Named(simple) to qname for Self-like returns
                            if let Ty::Struct(n) = &rt && n == &s.name {
                                return Ty::Struct(qname.clone());
                            }
                            rt
                        }).unwrap_or(Ty::Unit);
                        sigs.push((f.name.clone(), FnSig { params, ret, self_mutable: sig_self_mutable(f) }));
                    }
                }
                // Also register these methods under the plain type name, with
                // self/return types rewritten back to plain, so values whose
                // static type resolved to the plain name (e.g. a factory fn
                // returning Counter) can call imported methods. The qualified
                // entry above keeps the existing qname semantics; the plain
                // entry only fills gaps (local types win).
                let plain_rewrite = |t: &Ty| -> Ty {
                    match t {
                        Ty::Struct(n) if n == &qname => Ty::Struct(s.name.clone()),
                        other => other.clone(),
                    }
                };
                let qm = methods.entry(qname.clone()).or_default();
                for (mname, sig) in &sigs {
                    qm.entry(mname.clone()).or_insert_with(|| sig.clone());
                }
                let pm = methods.entry(s.name.clone()).or_default();
                for (mname, sig) in &sigs {
                    pm.entry(mname.clone()).or_insert(FnSig {
                        params: sig.params.iter().map(&plain_rewrite).collect(),
                        ret: plain_rewrite(&sig.ret),
                        self_mutable: sig.self_mutable,
                    });
                }
            }
        }
    }

    Ok(CheckCtx { user_func_names, funcs, structs, enums, methods, module_aliases: module_aliases.keys().cloned().collect(), self_ty: None, path: path.to_string(), ret_ty: Ty::Unit })
}

pub fn check_with_modules(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<(), MoroError> {
    let ctx = build_ctx(program, path, modules)?;

    // main not required for library modules; run() will report if missing

    for f in &program.functions {
        check_function(f, &ctx, None)?;
    }
    for s in &program.structs {
        for m in &s.methods { check_function(m, &ctx, Some(&s.name))?; }
    }
    for im in &program.impls {
        for m in &im.methods { check_function(m, &ctx, Some(&im.name))?; }
    }
    Ok(())
}

pub(crate) fn check_one_function(f: &Function, ctx: &CheckCtx, self_name: Option<&str>) -> Result<(), MoroError> {
    check_function(f, ctx, self_name)
}

fn resolve_self_type(t: &Option<TypeName>, self_name: &str) -> Ty {
    match t {
        Some(TypeName::SelfType) => Ty::Struct(self_name.to_string()),
        Some(other) => from_type_name(other),
        None => Ty::Unit,
    }
}

pub(crate) struct CheckCtx {
    user_func_names: std::collections::HashSet<String>,
    funcs: HashMap<String, FnSig>,
    structs: HashMap<String, Vec<(String, Ty)>>,
    enums: HashMap<String, Vec<(String, Vec<Ty>)>>,
    methods: HashMap<String, HashMap<String, FnSig>>,
    module_aliases: std::collections::HashSet<String>,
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
        (Pattern::Enum { enum_name, variant, fields, line: l2, col: c2 }, Ty::Struct(tn))
            if enum_name == tn && ctx.enums.contains_key(enum_name) => {
            check_pattern_fields(fields, enum_name, variant, env, ctx, *l2, *c2)
        }
        (Pattern::Struct { name, fields, line: l2, col: c2 }, Ty::Struct(tn))
            if name == tn && !ctx.enums.contains_key(name) => {
            check_struct_pattern_fields(fields, name, env, ctx, *l2, *c2)
        }
        _ => Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pattern_display(pat), ty_name(ty)), Some(Span::new(path, line, col)))),
    }
}

fn check_pattern_fields(fields: &[Pattern], enum_name: &str, variant: &str, env: &mut Env, ctx: &CheckCtx, line: usize, col: usize) -> Result<bool, MoroError> {
    let path = &ctx.path;
    let variants = ctx.enums.get(enum_name).ok_or_else(|| MoroError::type_err(format!("unknown enum '{}'", enum_name), Some(Span::new(path, line, col))))?;
    let payload = variants.iter().find(|(n, _)| n == variant).map(|(_, tys)| tys.clone())
        .ok_or_else(|| MoroError::type_err(format!("enum '{}' has no variant '{}' (available variants: {})", enum_name, variant, variants.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, line, col))))?;
    let what = format!("variant '{}::{}'", enum_name, variant);
    if fields.len() != payload.len() {
        return Err(MoroError::type_err(arity_msg(&what, payload.len(), fields.len()), Some(Span::new(path, line, col))));
    }
    let mut all_catchall = true;
    for (sub, sty) in fields.iter().zip(payload.iter()) {
        if !check_sub_pattern(sub, sty, env, ctx)? { all_catchall = false; }
    }
    Ok(all_catchall)
}

fn check_struct_pattern_fields(fields: &[(String, Pattern)], struct_name: &str, env: &mut Env, ctx: &CheckCtx, line: usize, col: usize) -> Result<bool, MoroError> {
    let path = &ctx.path;
    let def = ctx.structs.get(struct_name).cloned()
        .ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", struct_name), Some(Span::new(path, line, col))))?;
    let mut seen: Vec<String> = Vec::new();
    let mut all_catchall = true;
    for (fname, sub) in fields {
        if seen.contains(fname) {
            return Err(MoroError::type_err(format!("duplicate field '{}' in struct pattern", fname), Some(Span::new(path, line, col))));
        }
        seen.push(fname.clone());
        let ft = def.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone())
            .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", struct_name, fname, def.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, line, col))))?;
        if !check_sub_pattern(sub, &ft, env, ctx)? { all_catchall = false; }
    }
    Ok(all_catchall)
}

fn check_function(f: &Function, ctx: &CheckCtx, self_name: Option<&str>) -> Result<(), MoroError> {
    let mut env = Env::new();
    let self_ty = self_name.map(|n| Ty::Struct(n.to_string()));
    let mut local_ctx = CheckCtx {
        user_func_names: ctx.user_func_names.clone(),
        funcs: ctx.funcs.clone(),
        structs: ctx.structs.clone(),
        enums: ctx.enums.clone(),
        methods: ctx.methods.clone(),
        module_aliases: ctx.module_aliases.clone(),
        self_ty: self_ty.clone(),
        path: ctx.path.clone(),
        ret_ty: Ty::Unit,
    };
    for p in &f.params {
        let ty = match &p.ty {
            TypeName::SelfType => Ty::Struct(self_name.unwrap_or("Self").to_string()),
            _ => from_type_name_resolved(&p.ty, &local_ctx.structs),
        };
        let mutable = p.mutable;
        env.define(p.name.clone(), ty, mutable);
    }
    let ret = match &f.return_type {
        Some(TypeName::SelfType) => Ty::Struct(self_name.unwrap_or("Self").to_string()),
        Some(t) => from_type_name_resolved(t, &local_ctx.structs),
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

fn from_type_name_resolved(t: &TypeName, _structs: &HashMap<String, Vec<(String, Ty)>>) -> Ty {
    match t {
        TypeName::Qualified { module, name } => Ty::Struct(format!("{}::{}", module, name)),
        _ => from_type_name(t),
    }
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
            if let Some((_, mutable, _)) = env.lookup(name)
                && !mutable { return Err(MoroError::type_err(format!("{}() requires a mutable array: '{}' is immutable (declare it with 'let mut {}')", what, name, name), Some(Span::new(path, *l2, *c2)))); }
            Ok(())
        }
        Expr::SelfVal(l2, c2) => {
            if let Some((_, mutable, _)) = env.lookup("self")
                && !mutable { return Err(MoroError::type_err(format!("{}() requires a mutable array: 'self' is immutable (use a 'mut self' method)", what), Some(Span::new(path, *l2, *c2)))); }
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
            let sname = match tt {
                Ty::Struct(n) => n,
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *fl, *fc)))),
            };
            let fields = ctx.structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *fl, *fc))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, fields.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *fl, *fc))))?;
            Ok(ft)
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
                validate_type_name(tn, &ctx.structs, path, *line, *col)?;
            }
            let decl_ty = ty.as_ref().map(from_type_name);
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
            let sname = match tt {
                Ty::Struct(n) => n,
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            let fields = ctx.structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            let ft = fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
                .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, fields.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))?;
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
            env.define(name.clone(), elem_ty, false);
            let mut always_returns = false;
            for stmt in &body.stmts {
                let r = check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
                if r { always_returns = true; }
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
            env.define(name.clone(), elem_ty, false);
            let mut always_returns = false;
            for stmt in &body.stmts {
                let r = check_stmt(stmt, env, ctx, ret, loop_depth + 1)?;
                if r { always_returns = true; }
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
            let st = infer_expr(expr, env, ctx)?;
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
            let snap_before = env.snapshot();
            let mut arm_snaps: Vec<Vec<HashMap<String, (Ty, bool, bool)>>> = Vec::new();
            let mut all_return = true;
            for arm in arms {
                env.restore(snap_before.clone());
                env.push();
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
                    (Pattern::Enum { enum_name, variant, fields, line: pl, col: pc }, Ty::Struct(tn)) if enum_name == tn && ctx.enums.contains_key(enum_name) => {
                        if covered_enum_variants.contains(variant) { return Err(MoroError::type_err(format!("duplicate variant '{}' pattern", variant), Some(Span::new(path, arm.line, arm.col)))); }
                        let covers = check_pattern_fields(fields, enum_name, variant, env, ctx, *pl, *pc)?;
                        if covers { covered_enum_variants.push(variant.clone()); }
                    }
                    (Pattern::Struct { name, fields, line: pl, col: pc }, Ty::Struct(tn)) if name == tn && !ctx.enums.contains_key(name) => {
                        let covers = check_struct_pattern_fields(fields, name, env, ctx, *pl, *pc)?;
                        if covers { if struct_catchall { return Err(MoroError::type_err("duplicate wildcard pattern".to_string(), Some(Span::new(path, *pl, *pc)))); } struct_catchall = true; }
                    }
                    (pat, _) => {
                        let pname = pattern_display(pat);
                        return Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pname, ty_name(&st)), Some(Span::new(path, arm.line, arm.col))));
                    }
                }
                let r = check_block(&arm.body, env, ctx, ret, loop_depth)?;
                // check_block pushes/pops its own scope; but we pushed a pattern-binding scope - pop it
                env.pop();
                if !r { all_return = false; }
                arm_snaps.push(env.snapshot());
            }
            // exhaustiveness
            let enum_exhaustive = match &st { Ty::Struct(n) => ctx.enums.get(n).map(|vs| vs.iter().all(|(v, _)| covered_enum_variants.contains(v))).unwrap_or(false), _ => false };
            let exhaustive = has_wild || struct_catchall || enum_exhaustive || (matches!(st, Ty::Option(_)) && has_some && has_none) || (matches!(st, Ty::Result(_, _)) && has_ok && has_err);
            if !exhaustive {
                return Err(MoroError::type_err(format!("non-exhaustive match on {}", ty_name(&st)), Some(Span::new(path, *line, *col))));
            }
            env.restore(snap_before);
            for s in &arm_snaps { env.merge_moved_from(s); }
            Ok(all_return)
        }
    }
}

fn assignable(from: &Ty, to: &Ty) -> bool {
    if from == to { return true; }
    match (from, to) {
        (Ty::I64, Ty::I32) | (Ty::I32, Ty::I64) => true,
        (Ty::I32, Ty::F64) | (Ty::I64, Ty::F64) => true,
        (Ty::Array(a), Ty::Array(b)) => assignable(a, b),
        (Ty::Option(a), Ty::Option(b)) => assignable(a, b),
        (Ty::Result(ao, ae), Ty::Result(bo, be)) => assignable(ao, bo) && assignable(ae, be),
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
                Stmt::Expr(e) => { result = infer_expr(e, env, ctx); }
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
            let sname = match tt {
                Ty::Struct(n) => n,
                other => return Err(MoroError::type_err(format!("cannot access field '{}' on {}: expected a struct value", field, ty_name(&other)), Some(Span::new(path, *line, *col)))),
            };
            if ctx.enums.contains_key(&sname) {
                return Err(MoroError::type_err(format!("enum '{}' has no field '{}' (use match to access variant payload)", sname, field), Some(Span::new(path, *line, *col))));
            }
            let fields = structs.get(&sname).ok_or_else(|| MoroError::type_err(format!("unknown struct '{}'", sname), Some(Span::new(path, *line, *col))))?;
            fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone())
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
                    let t = infer_expr(e, env, ctx)?;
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
            let tt = check_block_value_ty(then_block, env, ctx, &ctx.ret_ty.clone())?;
            let et = check_block_value_ty(else_block, env, ctx, &ctx.ret_ty.clone())?;
            match unify_branch_ty(&tt, &et) {
                Some(t) => Ok(t),
                None => Err(MoroError::type_err(format!("if branches have different types: {} and {} (both branches must produce the same type)", ty_name(&tt), ty_name(&et)), Some(Span::new(path, *line, *col)))),
            }
        }
        Expr::Array { elements, line, col } => {
            if elements.is_empty() {
                return Err(MoroError::type_err("cannot infer type of empty array; add a type annotation", Some(Span::new(path, *line, *col))));
            }
            let mut elem_ty = infer_expr(&elements[0], env, ctx)?;
            for e in elements.iter().skip(1) {
                let et = infer_expr(e, env, ctx)?;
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
            let sname = match tt {
                Ty::Struct(n) => n,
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
            Ok(ft)
        }
        Expr::EnumConstruct { enum_name, variant, fields, line, col } => {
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
            for (i, (fv, ft)) in fields.iter().zip(payload.iter()).enumerate() {
                let vt = infer_expr_ex(fv, env, ctx, Some(ft))?;
                if !assignable(&vt, ft) {
                    return Err(MoroError::type_err(format!("type mismatch for variant '{}::{}' field {}: expected {}, got {}", enum_name, variant, i + 1, ty_name(ft), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Struct(enum_name.clone()))
        }
        Expr::StructLit { module, name, fields, line, col } => {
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
            let mut seen = HashMap::new();
            for (fname, fval) in fields {
                if seen.insert(fname.clone(), true).is_some() {
                    return Err(MoroError::type_err(format!("duplicate field '{}' in struct literal", fname), Some(Span::new(path, *line, *col))));
                }
                let ft = def.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone())
                    .ok_or_else(|| MoroError::type_err(format!("struct '{}' has no field '{}' (available fields: {})", resolved_name, fname, def.iter().map(|(n,_)| n.as_str()).collect::<Vec<_>>().join(", ")), Some(Span::new(path, *line, *col))))?;
                let vt = infer_expr(fval, env, ctx)?;
                if !assignable(&vt, &ft) {
                    return Err(MoroError::type_err(format!("type mismatch for field '{}': expected {}, got {}", fname, ty_name(&ft), ty_name(&vt)), Some(Span::new(path, *line, *col))));
                }
            }
            for (fname, _) in &def {
                if !seen.contains_key(fname) {
                    return Err(MoroError::type_err(format!("missing field '{}' in struct '{}' literal", fname, resolved_name), Some(Span::new(path, *line, *col))));
                }
            }
            Ok(Ty::Struct(resolved_name))
        }
        Expr::Match { expr, arms, line, col } => {
            let st = infer_expr(expr, env, ctx)?;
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
            let snap_before = env.snapshot();
            let mut arm_snaps = Vec::new();
            let mut out_ty: Option<Ty> = None;
            for arm in arms {
                env.restore(snap_before.clone());
                env.push();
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
                    (Pattern::Enum { enum_name, variant, fields, line: pl, col: pc }, Ty::Struct(tn)) if enum_name == tn && ctx.enums.contains_key(enum_name) => {
                        if covered_enum_variants.contains(variant) { return Err(MoroError::type_err(format!("duplicate variant '{}' pattern", variant), Some(Span::new(path, arm.line, arm.col)))); }
                        let covers = check_pattern_fields(fields, enum_name, variant, env, ctx, *pl, *pc)?;
                        if covers { covered_enum_variants.push(variant.clone()); }
                    }
                    (Pattern::Struct { name, fields, line: pl, col: pc }, Ty::Struct(tn)) if name == tn && !ctx.enums.contains_key(name) => {
                        let covers = check_struct_pattern_fields(fields, name, env, ctx, *pl, *pc)?;
                        if covers { if struct_catchall { return Err(MoroError::type_err("duplicate wildcard pattern".to_string(), Some(Span::new(path, *pl, *pc)))); } struct_catchall = true; }
                    }
                    (pat, _) => {
                        let pname = pattern_display(pat);
                        return Err(MoroError::type_err(format!("pattern '{}' does not match type {}", pname, ty_name(&st)), Some(Span::new(path, arm.line, arm.col))));
                    }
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
            let enum_exhaustive = match &st { Ty::Struct(n) => ctx.enums.get(n).map(|vs| vs.iter().all(|(v, _)| covered_enum_variants.contains(v))).unwrap_or(false), _ => false };
            let exhaustive = has_wild || struct_catchall || enum_exhaustive || (matches!(st, Ty::Option(_)) && has_some && has_none) || (matches!(st, Ty::Result(_, _)) && has_ok && has_err);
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
            let l = infer_expr(left, env, ctx)?;
            let r = infer_expr(right, env, ctx)?;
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
                    if l == r || (is_numeric(&l) && is_numeric(&r)) { Ok(Ty::Bool) }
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
                if callee == "map_get" || callee == "map_contains" || callee == "map_remove" {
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
                    let mt = infer_expr(&args[1], env, ctx)?;
                    if mt != Ty::String { return Err(MoroError::type_err(format!("expect() msg must be string, got {}", ty_name(&mt)), Some(Span::new(path, *line, *col)))); }
                    return match at {
                        Ty::Option(inner) => Ok(*inner),
                        Ty::Result(ok, _) => Ok(*ok),
                        other => Err(MoroError::type_err(format!("expect() expects Option or Result, got {}", ty_name(&other)), Some(Span::new(path, *line, *col)))),
                    };
                }
                if callee == "read_file" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("read_file() expects 1 arg (path), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = infer_expr(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("read_file() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::String), Box::new(Ty::String)));
                }
                if callee == "write_file" {
                    if args.len() != 2 { return Err(MoroError::type_err(format!("write_file() expects 2 args (path, content), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = infer_expr(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("write_file() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    let ct = infer_expr(&args[1], env, ctx)?;
                    if ct != Ty::String { return Err(MoroError::type_err(format!("write_file() content must be string, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Result(Box::new(Ty::Bool), Box::new(Ty::String)));
                }
                if callee == "file_exists" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("file_exists() expects 1 arg (path), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let pt = infer_expr(&args[0], env, ctx)?;
                    if pt != Ty::String { return Err(MoroError::type_err(format!("file_exists() path must be string, got {}", ty_name(&pt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Bool);
                }
                if callee == "args" {
                    if !args.is_empty() { return Err(MoroError::type_err(format!("args() expects no args, got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Array(Box::new(Ty::String)));
                }
                if callee == "env_get" {
                    if args.len() != 1 { return Err(MoroError::type_err(format!("env_get() expects 1 arg (name), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let nt = infer_expr(&args[0], env, ctx)?;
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
                    let mt = infer_expr(&args[0], env, ctx)?;
                    if mt != Ty::String { return Err(MoroError::type_err(format!("panic() message must be string, got {}", ty_name(&mt)), Some(Span::new(path, *line, *col)))); }
                    return Ok(Ty::Unit);
                }
                if callee == "assert" {
                    if args.len() != 1 && args.len() != 2 { return Err(MoroError::type_err(format!("assert() expects 1 or 2 args (cond, msg?), got {}", args.len()), Some(Span::new(path, *line, *col)))); }
                    let ct = infer_expr(&args[0], env, ctx)?;
                    if ct != Ty::Bool { return Err(MoroError::type_err(format!("assert() condition must be bool, got {}", ty_name(&ct)), Some(Span::new(path, *line, *col)))); }
                    if args.len() == 2 {
                        let mt = infer_expr(&args[1], env, ctx)?;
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
                    let at = peek_expr_type(&args[0], env, ctx)?;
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
            for (a, p) in args.iter().zip(sig.params.iter()) {
                let at = infer_expr_ex(a, env, ctx, Some(p))?;
                if !assignable(&at, p) { return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col)))); }
            }
            Ok(sig.ret.clone())
        }
        Expr::Lambda { params, ret_ty, body, line, col } => {
            for p in params {
                validate_type_name(&p.ty, &ctx.structs, path, *line, *col)?;
            }
            if let Some(rt) = ret_ty {
                validate_type_name(rt, &ctx.structs, path, *line, *col)?;
            }
            let mut lenv = Env { scopes: env.snapshot() };
            let mut param_tys: Vec<Ty> = Vec::new();
            for p in params {
                let ty = if matches!(p.ty, TypeName::SelfType) {
                    ctx.self_ty.clone().unwrap_or_else(|| from_type_name_resolved(&p.ty, &ctx.structs))
                } else {
                    from_type_name_resolved(&p.ty, &ctx.structs)
                };
                lenv.define(p.name.clone(), ty.clone(), p.mutable);
                param_tys.push(ty);
            }
            let ret = match ret_ty {
                None => Ty::Unit,
                Some(TypeName::SelfType) => ctx.self_ty.clone().unwrap_or_else(|| from_type_name_resolved(ret_ty.as_ref().unwrap(), &ctx.structs)),
                Some(t) => from_type_name_resolved(t, &ctx.structs),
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
                module_aliases: ctx.module_aliases.clone(),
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
                    for (a, p) in args.iter().zip(sig.params.iter()) {
                        let at = infer_expr_ex(a, env, ctx, Some(p))?;
                        if !assignable(&at, p) { return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col)))); }
                    }
                    return Ok(sig.ret);
                }
                // static method call: Type.method(...)
                if (ctx.structs.contains_key(name) || ctx.methods.contains_key(name))
                    && let Some(msig) = ctx.methods.get(name).and_then(|m| m.get(method)).cloned() {
                    let has_self = msig.params.first().map(|p| p == &Ty::Struct(name.clone())).unwrap_or(false);
                    if has_self { return Err(MoroError::type_err(format!("method '{}.{}' requires self: call it on an instance", name, method), Some(Span::new(path, *line, *col)))); }
                    let expected_args = msig.params.len();
                    if expected_args != args.len() { return Err(MoroError::type_err(arity_msg(&format!("method '{}.{}'", name, method), expected_args, args.len()), Some(Span::new(path, *line, *col)))); }
                    let offset = msig.params.len() - expected_args;
                    for (i, a) in args.iter().enumerate() {
                        let p = &msig.params[i + offset];
                        let at = infer_expr_ex(a, env, ctx, Some(p))?;
                        if !assignable(&at, p) { return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col)))); }
                    }
                    return Ok(msig.ret);
                }
            }
            // Peek at the receiver type first so we can decide whether the
            // method consumes it: `mut self` methods move the receiver,
            // plain `self` methods only borrow (peek) it.
            let tt = peek_expr_type(target, env, ctx)?;
            if method == "clone" && args.is_empty() {
                let has_user_clone = matches!(&tt, Ty::Struct(n) if ctx.methods.get(n).map(|m| m.contains_key("clone")).unwrap_or(false));
                if !has_user_clone { return Ok(tt); }
            }
            if matches!(tt, Ty::String | Ty::Array(_) | Ty::Map(_, _)) {
                return check_dot_method(&tt, target, method, args, env, ctx, Span::new(path, *line, *col));
            }
            let sname = match &tt { Ty::Struct(n) => n.clone(), other => return Err(MoroError::type_err(format!("cannot call method on {}", ty_name(other)), Some(Span::new(path, *line, *col)))) };
            let sig = ctx.methods.get(&sname).and_then(|m| m.get(method)).ok_or_else(|| {
                let mut avail: Vec<&String> = ctx.methods.get(&sname).map(|m| m.keys().collect()).unwrap_or_default();
                avail.sort();
                let hint = if avail.is_empty() { String::new() } else { format!(" (available methods: {})", avail.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) };
                MoroError::type_err(format!("unknown method '{}.{}'{}", sname, method, hint), Some(Span::new(path, *line, *col)))
            })?.clone();
            if sig.self_mutable {
                infer_expr(target, env, ctx)?;
            }
            let has_self = sig.params.first().map(|p| p == &Ty::Struct(sname.clone())).unwrap_or(false);
            let expected_args = if has_self { sig.params.len() - 1 } else { sig.params.len() };
            if expected_args != args.len() { return Err(MoroError::type_err(arity_msg(&format!("method '{}.{}'", sname, method), expected_args, args.len()), Some(Span::new(path, *line, *col)))); }
            let offset = sig.params.len() - expected_args;
            for (i, a) in args.iter().enumerate() {
                let p = &sig.params[i + offset];
                let at = infer_expr_ex(a, env, ctx, Some(p))?;
                if !assignable(&at, p) { return Err(MoroError::type_err(format!("argument type mismatch: expected {}, got {}", ty_name(p), ty_name(&at)), Some(Span::new(path, *line, *col)))); }
            }
            Ok(sig.ret.clone())
        }
    }
}
