use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::fs;
use std::rc::Rc;

use crate::ast::*;
use crate::error::Span;
use crate::error::MoroError;

#[derive(Debug, Clone)]
pub enum Value {
    I32(i32),
    I64(i64),
    F64(f64),
    Bool(bool),
    String(String),
    Array(Vec<Value>),
    Map(Arc<Mutex<Vec<(Value, Value)>>>),
    Struct { name: String, fields: Vec<(String, Value)> },
    Enum { name: String, variant: String, fields: Vec<Value> },
    OptionVal(Option<Box<Value>>),
    ResultVal(Result<Box<Value>, Box<Value>>),
    Fn { func: Arc<Function>, captures: Vec<(String, Value, bool)>, origin: String },
    Unit,
}

fn name_suffix_eq(a: &str, b: &str) -> bool {
    if a == b { return true; }
    let suffix = |full: &str, plain: &str| {
        full.len() > plain.len() + 2 && full.ends_with(plain) && full.as_bytes()[full.len() - plain.len() - 2] == b':' && full.as_bytes()[full.len() - plain.len() - 1] == b':'
    };
    suffix(a, b) || suffix(b, a)
}

impl Value {
    fn is_copy(&self) -> bool {
        match self {
            Value::I32(_) | Value::I64(_) | Value::F64(_) | Value::Bool(_) | Value::Unit | Value::Fn { .. } => true,
            Value::OptionVal(Some(v)) => v.is_copy(),
            Value::OptionVal(None) => true,
            Value::ResultVal(Ok(v)) | Value::ResultVal(Err(v)) => v.is_copy(),
            _ => false,
        }
    }

    fn type_name(&self) -> String {
        match self {
            Value::I32(_) => "i32".into(),
            Value::I64(_) => "i64".into(),
            Value::F64(_) => "f64".into(),
            Value::Bool(_) => "bool".into(),
            Value::String(_) => "string".into(),
            Value::Array(_) => "array".into(),
            Value::Map(_) => "map".into(),
            Value::Struct { name, .. } => name.clone(),
            Value::Enum { name, .. } => name.clone(),
            Value::OptionVal(_) => "Option".into(),
            Value::ResultVal(_) => "Result".into(),
            Value::Unit => "()".into(),
            Value::Fn { .. } => "fn".into(),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::I32(n) => write!(f, "{}", n),
            Value::I64(n) => write!(f, "{}", n),
            Value::F64(n) => write!(f, "{}", n),
            Value::Bool(b) => write!(f, "{}", b),
            Value::String(s) => write!(f, "{}", s),
            Value::Array(items) => {
                write!(f, "[")?;
                for (i, it) in items.iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    match it {
                        Value::String(s) => write!(f, "{}", s)?,
                        other => write!(f, "{}", other)?,
                    }
                }
                write!(f, "]")
            }
            Value::Map(m) => {
                write!(f, "{{")?;
                for (i, (k, v)) in lock_map(m).iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    match k {
                        Value::String(s) => write!(f, "{}: ", s)?,
                        other => write!(f, "{}: ", other)?,
                    }
                    match v {
                        Value::String(s) => write!(f, "{}", s)?,
                        other => write!(f, "{}", other)?,
                    }
                }
                write!(f, "}}")
            }
            Value::Struct { name, fields } => {
                write!(f, "{} {{ ", name)?;
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 { write!(f, ", ")?; }
                    match v {
                        Value::String(s) => write!(f, "{}: {}", k, s)?,
                        other => write!(f, "{}: {}", k, other)?,
                    }
                }
                write!(f, " }}")
            }
            Value::OptionVal(Some(v)) => match v.as_ref() {
                Value::String(s) => write!(f, "Some({})", s),
                other => write!(f, "Some({})", other),
            },
            Value::OptionVal(None) => write!(f, "None"),
            Value::ResultVal(Ok(v)) => match v.as_ref() {
                Value::String(s) => write!(f, "Ok({})", s),
                other => write!(f, "Ok({})", other),
            },
            Value::ResultVal(Err(e)) => match e.as_ref() {
                Value::String(s) => write!(f, "Err({})", s),
                other => write!(f, "Err({})", other),
            },
            Value::Enum { variant, fields, .. } => {
                if fields.is_empty() {
                    write!(f, "{}", variant)
                } else {
                    write!(f, "{}(", variant)?;
                    for (i, v) in fields.iter().enumerate() {
                        if i > 0 { write!(f, ", ")?; }
                        match v {
                            Value::String(s) => write!(f, "{}", s)?,
                            other => write!(f, "{}", other)?,
                        }
                    }
                    write!(f, ")")
                }
            }
            Value::Unit => write!(f, "()"),
            Value::Fn { .. } => write!(f, "<fn>"),
        }
    }
}

#[derive(Debug, Clone)]
struct Binding {
    value: Option<Value>, // None = moved
    mutable: bool,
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

    fn define(&mut self, name: String, value: Value, mutable: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, Binding { value: Some(value), mutable });
        }
    }

    fn get(&mut self, name: &str, path: &str, line: usize, col: usize) -> Result<Value, MoroError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.get_mut(name) {
                if let Some(v) = &b.value && v.is_copy() {
                    return Ok(v.clone());
                }
                if let Some(v) = b.value.take() {
                    return Ok(v);
                } else {
                    return Err(MoroError::runtime_at(format!("use of moved value '{}' (value was moved earlier; reassign it, or clone() it before moving)", name), crate::error::Span::new(path, line, col)));
                }
            }
        }
        Err(MoroError::runtime_at(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), crate::error::Span::new(path, line, col)))
    }

    fn peek(&self, name: &str, path: &str, line: usize, col: usize) -> Result<&Value, MoroError> {
        for scope in self.scopes.iter().rev() {
            if let Some(b) = scope.get(name) {
                if let Some(v) = &b.value {
                    return Ok(v);
                } else {
                    return Err(MoroError::runtime_at(format!("use of moved value '{}' (value was moved earlier; reassign it, or clone() it before moving)", name), crate::error::Span::new(path, line, col)));
                }
            }
        }
        Err(MoroError::runtime_at(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), crate::error::Span::new(path, line, col)))
    }

    fn peek_mut(&mut self, name: &str, path: &str, line: usize, col: usize) -> Result<&mut Value, MoroError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.get_mut(name) {
                if !b.mutable {
                    return Err(MoroError::runtime_at(format!("cannot assign to immutable variable '{}'", name), crate::error::Span::new(path, line, col)));
                }
                if let Some(v) = b.value.as_mut() {
                    return Ok(v);
                } else {
                    return Err(MoroError::runtime_at(format!("use of moved value '{}' (value was moved earlier; reassign it, or clone() it before moving)", name), crate::error::Span::new(path, line, col)));
                }
            }
        }
        Err(MoroError::runtime_at(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), crate::error::Span::new(path, line, col)))
    }

    fn is_mutable(&self, name: &str) -> Option<bool> {
        for scope in self.scopes.iter().rev() {
            if let Some(b) = scope.get(name) { return Some(b.mutable); }
        }
        None
    }

    fn assign(&mut self, name: &str, value: Value, path: &str, line: usize, col: usize) -> Result<(), MoroError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(b) = scope.get_mut(name) {
                if !b.mutable {
                    return Err(MoroError::runtime_at(format!("cannot assign to immutable variable '{}'", name), crate::error::Span::new(path, line, col)));
                }
                b.value = Some(value);
                return Ok(());
            }
        }
        Err(MoroError::runtime_at(format!("undefined variable '{}' (not declared in this scope; check the spelling or declare it with 'let')", name), crate::error::Span::new(path, line, col)))
    }
}

pub fn run(program: &Program, path: &str) -> Result<(), MoroError> {
    run_with_modules(program, path, &HashMap::new(), &[])
}

fn build_interpreter(program: &Program, path: &str, modules: &HashMap<String, Program>, program_args: &[String]) -> Interpreter {
    let mut functions: HashMap<String, Rc<Function>> = program.functions.iter().map(|f| (f.name.clone(), Rc::new(f.clone()))).collect();
    let mut methods: HashMap<String, HashMap<String, Rc<Function>>> = HashMap::new();
    let mut fn_origin: HashMap<String, String> = program.functions.iter().map(|f| (f.name.clone(), String::new())).collect();
    let mut method_origin: HashMap<(String, String), String> = HashMap::new();
    let mut qualified_fn: HashMap<(String, String), String> = HashMap::new();

    for s in &program.structs {
        let m = methods.entry(s.name.clone()).or_default();
        for f in &s.methods { method_origin.insert((s.name.clone(), f.name.clone()), String::new()); m.insert(f.name.clone(), Rc::new(f.clone())); }
    }
    for im in &program.impls {
        let m = methods.entry(im.name.clone()).or_default();
        for f in &im.methods { method_origin.insert((im.name.clone(), f.name.clone()), String::new()); m.insert(f.name.clone(), Rc::new(f.clone())); }
    }

    // Importers: main program first, then each module (sorted by key), so
    // nested imports (module importing another module) also register.
    let mut importers: Vec<(&str, &Vec<crate::ast::ImportDecl>)> = vec![(path, &program.imports)];
    let mut mod_keys: Vec<&String> = modules.keys().collect();
    mod_keys.sort();
    for k in &mod_keys {
        if let Some(mp) = modules.get(*k) {
            importers.push((k.as_str(), &mp.imports));
        }
    }
    for (imp_path, imports) in &importers {
    let caller_token = if *imp_path == path { String::new() } else { module_origin_token(imp_path) };
    for imp in imports.iter() {
        if let Some(alias) = &imp.alias {
            let base = std::path::Path::new(imp_path).parent().unwrap_or(std::path::Path::new("."));
            let resolved = if std::path::Path::new(&imp.path).is_absolute() { std::path::PathBuf::from(&imp.path) } else { base.join(&imp.path) };
            let key = resolved.to_string_lossy().to_string();
            if let Some(mp) = modules.get(&key) {
                let token = module_origin_token(&key);
                let mut aliases = vec![alias.clone()];
                let stem = module_stem_alias(&key);
                if !aliases.contains(&stem) { aliases.push(stem); }
                for f in &mp.functions {
                    let canon = format!("{}::{}", token, f.name);
                    functions.entry(canon.clone()).or_insert_with(|| Rc::new(f.clone()));
                    fn_origin.entry(canon.clone()).or_insert_with(|| token.clone());
                    for a in &aliases {
                        let qk = format!("{}::{}", a, f.name);
                        qualified_fn.insert((caller_token.clone(), qk.clone()), canon.clone());
                        functions.entry(qk.clone()).or_insert_with(|| Rc::new(f.clone()));
                        fn_origin.entry(qk).or_insert_with(|| token.clone());
                    }
                }
                for s in &mp.structs {
                    if s.is_pub {
                        let qname = format!("{}::{}", alias, s.name);
                        let mm = methods.entry(qname.clone()).or_default();
                        for f in &s.methods { method_origin.insert((qname.clone(), f.name.clone()), token.clone()); mm.insert(f.name.clone(), Rc::new(f.clone())); }
                        for im2 in &mp.impls {
                            if im2.name == s.name { for f in &im2.methods { method_origin.insert((qname.clone(), f.name.clone()), token.clone()); mm.insert(f.name.clone(), Rc::new(f.clone())); } }
                        }
                        let pm = methods.entry(s.name.clone()).or_default();
                        for f in &s.methods { method_origin.entry((s.name.clone(), f.name.clone())).or_insert_with(|| token.clone()); pm.entry(f.name.clone()).or_insert(Rc::new(f.clone())); }
                        for im2 in &mp.impls {
                            if im2.name == s.name { for f in &im2.methods { method_origin.entry((s.name.clone(), f.name.clone())).or_insert_with(|| token.clone()); pm.entry(f.name.clone()).or_insert(Rc::new(f.clone())); } }
                        }
                    }
                }
            }
        }
    }
    }

    // Plain sibling names: register module functions under their plain name when the
    // name is unambiguous (defined in exactly one module), is not a main function,
    // and does not shadow a builtin in main code. This lets module-internal plain
    // calls and fn-as-value references resolve in the interpreter.
    {
        let mut plain_count: HashMap<String, usize> = HashMap::new();
        for mp in modules.values() {
            for f in &mp.functions { *plain_count.entry(f.name.clone()).or_insert(0) += 1; }
        }
        for (mkey, mp) in modules.iter() {
            let plain_origin = module_origin_token(mkey);
            for f in &mp.functions {
                let is_builtin = matches!(f.name.as_str(), "print" | "len" | "clone" | "push" | "pop" | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "ok_or" | "unwrap" | "expect" | "read_file" | "write_file" | "file_exists" | "args" | "env_get" | "read_line" | "exit" | "panic" | "assert" | "abs" | "min" | "max" | "clamp" | "sign" | "pow" | "to_string" | "contains" | "starts_with" | "ends_with" | "trim" | "replace" | "split" | "join" | "char_at" | "substring" | "index_of" | "parse_int" | "map_new" | "map_insert" | "map_get" | "map_contains" | "map_remove" | "sort" | "sqrt" | "Some" | "None" | "Ok" | "Err" | "parse_float" | "is_empty" | "map_keys" | "map_values" | "reverse" | "to_upper" | "to_lower" | "repeat");
                if plain_count.get(&f.name) == Some(&1)
                    && !program.functions.iter().any(|mf| mf.name == f.name)
                    && !functions.contains_key(&f.name)
                    && !is_builtin {
                    fn_origin.insert(f.name.clone(), plain_origin.clone());
                    functions.entry(f.name.clone()).or_insert_with(|| Rc::new(f.clone()));
                }
            }
        }
    }

    Interpreter { functions, methods, fn_origin, method_origin, qualified_fn, origin_stack: Vec::new(), path: path.to_string(), program_args: program_args.to_vec() }
}

pub fn run_with_modules(program: &Program, path: &str, modules: &HashMap<String, Program>, program_args: &[String]) -> Result<(), MoroError> {
    let mut interp = build_interpreter(program, path, modules, program_args);
    interp.call_function("main", vec![], None)?;
    Ok(())
}

/// Streaming construction: create an empty interpreter and register functions
/// one parsed chunk at a time (see lib.rs streaming drivers).
pub(crate) fn module_origin_token(key: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let c = std::path::Path::new(key).canonicalize()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| key.to_string());
    let mut h = DefaultHasher::new();
    c.hash(&mut h);
    format!("__mod_{:x}", h.finish())
}

pub(crate) fn module_stem_alias(key: &str) -> String {
    std::path::Path::new(key).file_stem().and_then(|s| s.to_str()).unwrap_or("mod")
        .replace(|c: char| !c.is_alphanumeric() && c != '_', "_")
}

enum PlaceStep {
    Field(String, usize, usize),
    Index(i64, usize, usize),
}
pub(crate) fn prepare_empty(path: &str, program_args: &[String]) -> Interpreter {
    Interpreter { functions: HashMap::new(), methods: HashMap::new(), fn_origin: HashMap::new(), method_origin: HashMap::new(), qualified_fn: HashMap::new(), origin_stack: Vec::new(), path: path.to_string(), program_args: program_args.to_vec() }
}

impl Interpreter {
    pub(crate) fn register_fn(&mut self, f: Function) {
        self.fn_origin.insert(f.name.clone(), String::new());
        self.functions.insert(f.name.clone(), Rc::new(f));
    }
    pub(crate) fn register_fn_with_origin(&mut self, f: Function, origin: String) {
        self.fn_origin.insert(f.name.clone(), origin);
        self.functions.insert(f.name.clone(), Rc::new(f));
    }
    pub(crate) fn register_fn_qualified_aliases(&mut self, caller_origin: &str, aliases: &[String], target_key: &str, f: Function) {
        let token = module_origin_token(target_key);
        let canon = format!("{}::{}", token, f.name);
        self.functions.entry(canon.clone()).or_insert_with(|| Rc::new(f.clone()));
        self.fn_origin.entry(canon.clone()).or_insert_with(|| token.clone());
        for a in aliases {
            let q = format!("{}::{}", a, f.name);
            self.qualified_fn.insert((caller_origin.to_string(), q.clone()), canon.clone());
            self.functions.entry(q.clone()).or_insert_with(|| Rc::new(f.clone()));
            self.fn_origin.entry(q).or_insert_with(|| token.clone());
        }
    }
    pub(crate) fn register_method(&mut self, ty: &str, f: Function) {
        self.method_origin.insert((ty.to_string(), f.name.clone()), String::new());
        self.methods.entry(ty.to_string()).or_default().insert(f.name.clone(), Rc::new(f));
    }
    pub(crate) fn register_method_as_with_origin(&mut self, ty: &str, name: &str, f: Function, origin: String) {
        self.method_origin.insert((ty.to_string(), name.to_string()), origin);
        self.methods.entry(ty.to_string()).or_default().insert(name.to_string(), Rc::new(f));
    }
    pub(crate) fn register_method_as_plain_with_origin(&mut self, ty: &str, name: &str, f: Function, origin: String) {
        self.method_origin.entry((ty.to_string(), name.to_string())).or_insert(origin);
        self.methods.entry(ty.to_string()).or_default().entry(name.to_string()).or_insert(Rc::new(f));
    }
}

pub(crate) fn run_prepared(interp: &mut Interpreter) -> Result<(), MoroError> {
    interp.call_function("main", vec![], None)?;
    Ok(())
}

pub struct Session {
    interp: Interpreter,
    env: Env,
}

impl Session {
    pub fn new(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Session {
        let mut env = Env::new();
        env.push();
        Session { interp: build_interpreter(program, path, modules, &[]), env }
    }
    pub fn refresh(&mut self, program: &Program, path: &str, modules: &HashMap<String, Program>) {
        self.interp = build_interpreter(program, path, modules, &[]);
    }
    pub fn exec_stmts(&mut self, stmts: &[Stmt]) -> Result<Option<Value>, MoroError> {
        let mut last = None;
        for (idx, stmt) in stmts.iter().enumerate() {
            if idx + 1 == stmts.len() && let Stmt::Expr(e) = stmt {
                let v = self.interp.eval_expr(e, &mut self.env)?;
                last = Some(v);
                continue;
            }
            match self.interp.exec_stmt(stmt, &mut self.env)? {
                Flow::Next => {}
                Flow::Return(v) => return Ok(Some(v)),
                Flow::Break | Flow::ContinueLoop => {
                    return Err(MoroError::runtime_at("break/continue outside of loop", crate::error::Span::new(&self.interp.path, 1, 1)));
                }
            }
        }
        Ok(last)
    }
}

pub(crate) struct Interpreter {
    functions: HashMap<String, Rc<Function>>,
    methods: HashMap<String, HashMap<String, Rc<Function>>>,
    fn_origin: HashMap<String, String>,
    method_origin: HashMap<(String, String), String>,
    qualified_fn: HashMap<(String, String), String>,
    origin_stack: Vec<String>,
    path: String,
    program_args: Vec<String>,
}

enum Flow {
    Next,
    Return(Value),
    Break,
    ContinueLoop,
}

impl Interpreter {
    fn cur_origin(&self) -> &str {
        self.origin_stack.last().map(|s| s.as_str()).unwrap_or("")
    }

    fn resolve_qualified(&self, qname: &str) -> String {
        let origin = self.cur_origin().to_string();
        self.qualified_fn.get(&(origin, qname.to_string())).cloned().unwrap_or_else(|| qname.to_string())
    }

    fn resolve_fn_key(&self, name: &str) -> String {
        if name.contains("::") { return self.resolve_qualified(name); }
        let alias = self.cur_origin();
        if !alias.is_empty() {
            let k = format!("{}::{}", alias, name);
            if self.functions.contains_key(&k) { return k; }
        }
        name.to_string()
    }

    fn call_method_def(&mut self, ty: &str, method: &str, func: &Function, args: Vec<Value>, span: Option<crate::error::Span>) -> Result<Value, MoroError> {
        let origin = self.method_origin.get(&(ty.to_string(), method.to_string())).cloned().unwrap_or_default();
        self.origin_stack.push(origin);
        let res = self.call_function_def(func, args, span);
        self.origin_stack.pop();
        res
    }

    fn call_function(&mut self, name: &str, args: Vec<Value>, span: Option<crate::error::Span>) -> Result<Value, MoroError> {
        if name == "print" && !self.functions.contains_key(&self.resolve_fn_key(name)) {
            for (i, a) in args.iter().enumerate() {
                if i > 0 { print!(" "); }
                print!("{}", a);
            }
            println!();
            return Ok(Value::Unit);
        }

        let key = self.resolve_fn_key(name);
        let func = self.functions.get(&key).cloned()
            .ok_or_else(|| match &span {
                Some(s) => MoroError::runtime_at(format!("undefined function '{}'", name), s.clone()),
                None => MoroError::runtime(format!("undefined function '{}'", name)),
            })?;
        let origin = self.fn_origin.get(&key).cloned().unwrap_or_default();
        self.origin_stack.push(origin);
        let res = self.call_function_def(&func, args, span);
        self.origin_stack.pop();
        res
    }

    fn call_function_def(&mut self, func: &Function, args: Vec<Value>, span: Option<crate::error::Span>) -> Result<Value, MoroError> {
        if func.params.len() != args.len() {
            let msg = format!("function '{}' expects {} args, got {}", func.name, func.params.len(), args.len());
            return Err(match &span { Some(s) => MoroError::runtime_at(msg, s.clone()), None => MoroError::runtime(msg) });
        }

        let mut env = Env::new();
        for (p, a) in func.params.iter().zip(args) {
            let val = coerce_to_type(a, &p.ty, span.as_ref())?;
            env.define(p.name.clone(), val, p.mutable);
        }

        let flow = match self.exec_block(&func.body, &mut env) {
            Err(mut e) => {
                if let Some(v) = e.return_signal.take() {
                    Flow::Return(*v)
                } else {
                    return Err(e);
                }
            }
            Ok(f) => f,
        };
        match flow {
            Flow::Return(v) => {
                if let Some(rt) = &func.return_type {
                    coerce_to_type(v, rt, span.as_ref())
                } else {
                    Ok(v)
                }
            }
            Flow::Next => {
                if func.return_type.is_none() || matches!(func.return_type, Some(TypeName::Unit)) {
                    Ok(Value::Unit)
                } else {
                    let s = crate::error::Span::new(&self.path, func.line, func.col);
                    Err(MoroError::runtime_at(format!("function '{}' did not return a value", func.name), s))
                }
            }
            Flow::Break | Flow::ContinueLoop => {
                let s = span.unwrap_or_else(|| crate::error::Span::new(&self.path, func.line, func.col));
                Err(MoroError::runtime_at("break/continue outside of loop", s))
            }
        }
    }

    fn call_closure(&mut self, func: &Function, captures: &[(String, Value, bool)], origin: &str, args: Vec<Value>, span: Option<Span>) -> Result<Value, MoroError> {
        if func.params.len() != args.len() {
            return Err(match &span {
                Some(sp) => MoroError::runtime_at(format!("function '{}' expects {} args, got {}", func.name, func.params.len(), args.len()), sp.clone()),
                None => MoroError::runtime(format!("function '{}' expects {} args, got {}", func.name, func.params.len(), args.len())),
            });
        }
        let mut env = Env::new();
        for (n, v, m) in captures {
            env.define(n.clone(), deep_clone_value(v), *m);
        }
        for (p, a) in func.params.iter().zip(args) {
            let val = coerce_to_type(a, &p.ty, span.as_ref())?;
            env.define(p.name.clone(), val, p.mutable);
        }
        self.origin_stack.push(origin.to_string());
        let exec_res = self.exec_block(&func.body, &mut env);
        self.origin_stack.pop();
        let flow = match exec_res {
            Err(mut e) => {
                if let Some(v) = e.return_signal.take() {
                    Flow::Return(*v)
                } else {
                    return Err(e);
                }
            }
            Ok(f) => f,
        };
        match flow {
            Flow::Return(v) => {
                if let Some(rt) = &func.return_type {
                    coerce_to_type(v, rt, span.as_ref())
                } else {
                    Ok(v)
                }
            }
            Flow::Next => {
                if func.return_type.is_none() || matches!(func.return_type, Some(TypeName::Unit)) {
                    Ok(Value::Unit)
                } else {
                    Err(MoroError::runtime_at(
                        format!("function '{}' did not return a value", func.name),
                        Span::new(&self.path, func.line, func.col),
                    ))
                }
            }
            Flow::Break | Flow::ContinueLoop => Err(match &span {
                Some(sp) => MoroError::runtime_at("break/continue outside of loop".to_string(), sp.clone()),
                None => MoroError::runtime("break/continue outside of loop".to_string()),
            }),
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

    fn eval_block_value(&mut self, block: &Block, env: &mut Env) -> Result<Value, MoroError> {
        env.push();
        let n = block.stmts.len();
        for (i, stmt) in block.stmts.iter().enumerate() {
            let is_last = i + 1 == n;
            if is_last
                && let Stmt::Expr(e) = stmt {
                    let v = self.eval_expr(e, env);
                    env.pop();
                    return v;
                }
            match self.exec_stmt(stmt, env) {
                Ok(Flow::Next) => {}
                Ok(Flow::Return(v)) => { env.pop(); return Err(MoroError::return_signal(v)); }
                Ok(Flow::Break) | Ok(Flow::ContinueLoop) => {
                    env.pop();
                    return Err(MoroError::runtime_at("break/continue outside of loop", crate::error::Span::new(&self.path, 0, 0)));
                }
                Err(e) => { env.pop(); return Err(e); }
            }
        }
        env.pop();
        Ok(Value::Unit)
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_dot_method(&mut self, target: &Expr, target_val: Value, method: &str, args: &[Expr], env: &mut Env, span: crate::error::Span, place: Option<(String, Vec<PlaceStep>)>) -> Result<Value, MoroError> {
        let err = |msg: String| MoroError::runtime_at(msg, span.clone());
        let recv_ty = target_val.type_name();
        let expect_str = |v: &Value| -> Result<String, MoroError> {
            match v {
                Value::String(s) => Ok(s.clone()),
                other => Err(err(format!("{}() method expects a string receiver, got {}", method, other.type_name()))),
            }
        };
        match method {
            "clone" => {
                if !args.is_empty() { return Err(err(format!("clone() method expects 0 args, got {}", args.len()))); }
                Ok(deep_clone_value(&target_val))
            }
            "len" => {
                if !args.is_empty() { return Err(err(format!("len() method expects 0 args, got {}", args.len()))); }
                match target_val {
                    Value::String(s) => Ok(Value::I64(s.chars().count() as i64)),
                    Value::Array(items) => Ok(Value::I64(items.len() as i64)),
                    Value::Map(m) => Ok(Value::I64(lock_map(&m).len() as i64)),
                    other => Err(err(format!("len() method expects string, array or map receiver, got {}", other.type_name()))),
                }
            }
            "trim" => {
                if !args.is_empty() { return Err(err(format!("trim() method expects 0 args, got {}", args.len()))); }
                Ok(Value::String(expect_str(&target_val)?.trim().to_string()))
            }
            "split" => {
                if args.len() != 1 { return Err(err(format!("split() method expects 1 arg (separator), got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                let sep = match self.peek_value(&args[0], env)? { Value::String(s) => s, other => return Err(err(format!("split() separator must be string, got {}", other.type_name()))) };
                Ok(Value::Array(s.split(&sep).map(|p| Value::String(p.to_string())).collect()))
            }
            "replace" => {
                if args.len() != 2 { return Err(err(format!("replace() method expects 2 args (from, to), got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                let from = match self.peek_value(&args[0], env)? { Value::String(s) => s, other => return Err(err(format!("replace() 'from' must be string, got {}", other.type_name()))) };
                let to = match self.peek_value(&args[1], env)? { Value::String(s) => s, other => return Err(err(format!("replace() 'to' must be string, got {}", other.type_name()))) };
                Ok(Value::String(s.replace(&from, &to)))
            }
            "contains" | "starts_with" | "ends_with" => {
                if args.len() != 1 { return Err(err(format!("{}() method expects 1 arg, got {}", method, args.len()))); }
                let s = expect_str(&target_val)?;
                let needle = match self.peek_value(&args[0], env)? { Value::String(s) => s, other => return Err(err(format!("{}() argument must be string, got {}", method, other.type_name()))) };
                Ok(Value::Bool(match method {
                    "contains" => s.contains(&needle),
                    "starts_with" => s.starts_with(&needle),
                    _ => s.ends_with(&needle),
                }))
            }
            "char_at" => {
                if args.len() != 1 { return Err(err(format!("char_at() method expects 1 arg (index), got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                let i = match self.eval_expr(&args[0], env)? {
                    Value::I64(v) => v,
                    Value::I32(v) => v as i64,
                    other => return Err(err(format!("char_at() expects integer index, got {}", other.type_name()))),
                };
                if i < 0 { return Ok(Value::OptionVal(None)); }
                Ok(Value::OptionVal(s.chars().nth(i as usize).map(|c| Box::new(Value::String(c.to_string())))))
            }
            "substring" => {
                if args.len() != 2 { return Err(err(format!("substring() method expects 2 args (start, len), got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                let start = match self.eval_expr(&args[0], env)? {
                    Value::I64(v) => v,
                    Value::I32(v) => v as i64,
                    other => return Err(err(format!("substring() expects integer start, got {}", other.type_name()))),
                };
                let len = match self.eval_expr(&args[1], env)? {
                    Value::I64(v) => v,
                    Value::I32(v) => v as i64,
                    other => return Err(err(format!("substring() expects integer len, got {}", other.type_name()))),
                };
                let chars: Vec<char> = s.chars().collect();
                if start < 0 || len < 0 || (start as usize) + (len as usize) > chars.len() {
                    return Err(err(format!("substring() out of bounds: start={}, len={}, char_len={}", start, len, chars.len())));
                }
                Ok(Value::String(chars[(start as usize)..((start as usize) + (len as usize))].iter().collect()))
            }
            "index_of" => {
                if args.len() != 1 { return Err(err(format!("index_of() method expects 1 arg (needle), got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                let needle = match self.peek_value(&args[0], env)? { Value::String(s) => s, other => return Err(err(format!("index_of() argument must be string, got {}", other.type_name()))) };
                if needle.is_empty() { return Ok(Value::I64(0)); }
                let chars: Vec<char> = s.chars().collect();
                let needle_chars: Vec<char> = needle.chars().collect();
                let mut found: i64 = -1;
                if !needle_chars.is_empty() && needle_chars.len() <= chars.len() {
                    for i in 0..=(chars.len() - needle_chars.len()) {
                        if chars[i..i + needle_chars.len()] == needle_chars[..] { found = i as i64; break; }
                    }
                }
                Ok(Value::I64(found))
            }
            "parse_int" => {
                if !args.is_empty() { return Err(err(format!("parse_int() method expects 0 args, got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                match s.trim().parse::<i64>() {
                    Ok(v) => Ok(Value::ResultVal(Ok(Box::new(Value::I64(v))))),
                    Err(_) => Ok(Value::ResultVal(Err(Box::new(Value::String("invalid integer".to_string()))))),
                }
            }
            "parse_float" => {
                if !args.is_empty() { return Err(err(format!("parse_float() method expects 0 args, got {}", args.len()))); }
                let s = expect_str(&target_val)?;
                match s.trim().parse::<f64>() {
                    Ok(v) => Ok(Value::ResultVal(Ok(Box::new(Value::F64(v))))),
                    Err(_) => Ok(Value::ResultVal(Err(Box::new(Value::String("invalid float".to_string()))))),
                }
            }
            "is_empty" => {
                if !args.is_empty() { return Err(err(format!("is_empty() method expects 0 args, got {}", args.len()))); }
                match &target_val {
                    Value::String(s) => Ok(Value::Bool(s.is_empty())),
                    Value::Array(items) => Ok(Value::Bool(items.is_empty())),
                    Value::Map(m) => Ok(Value::Bool(lock_map(m).is_empty())),
                    other => Err(err(format!("is_empty() method expects string, array or map receiver, got {}", other.type_name()))),
                }
            }
            "push" => {
                if args.len() != 1 { return Err(err(format!("push() method expects 1 arg (value), got {}", args.len()))); }
                match target {
                    Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. } => {
                        self.check_mutable_root(target, env, "push")?;
                        let (root, steps) = match place {
                            Some(p) => p,
                            None => self.place_steps_validated(target, env, span.line, span.col)?,
                        };
                        let val = self.eval_expr(&args[0], env)?;
                        let arr = self.apply_place_steps(env, &root, &steps)?;
                        match arr {
                            Value::Array(items) => { items.push(val); Ok(Value::Unit) }
                            other => Err(err(format!("push() expects array, got {}", other.type_name()))),
                        }
                    }
                    _ => Err(err("push() method requires a mutable array variable, field, or index path as receiver".into())),
                }
            }
            "pop" => {
                if !args.is_empty() { return Err(err(format!("pop() method expects 0 args, got {}", args.len()))); }
                match target {
                    Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. } => {
                        self.check_mutable_root(target, env, "pop")?;
                        let (root, steps) = match place {
                            Some(p) => p,
                            None => self.place_steps_validated(target, env, span.line, span.col)?,
                        };
                        let arr = self.apply_place_steps(env, &root, &steps)?;
                        match arr {
                            Value::Array(items) => Ok(Value::OptionVal(items.pop().map(Box::new))),
                            other => Err(err(format!("pop() expects array, got {}", other.type_name()))),
                        }
                    }
                    _ => Err(err("pop() method requires a mutable array variable, field, or index path as receiver".into())),
                }
            }
            "reverse" => {
                if !args.is_empty() { return Err(err(format!("reverse() method expects 0 args, got {}", args.len()))); }
                match target {
                    Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. } => {
                        self.check_mutable_root(target, env, "reverse")?;
                        let (root, steps) = match place {
                            Some(p) => p,
                            None => self.place_steps_validated(target, env, span.line, span.col)?,
                        };
                        let arr = self.apply_place_steps(env, &root, &steps)?;
                        match arr {
                            Value::Array(items) => { items.reverse(); Ok(Value::Unit) }
                            other => Err(err(format!("reverse() expects array, got {}", other.type_name()))),
                        }
                    }
                    _ => Err(err("reverse() method requires a mutable array variable, field, or index path as receiver".into())),
                }
            }
            "keys" | "values" => {
                if !args.is_empty() { return Err(err(format!("{}() method expects 0 args, got {}", method, args.len()))); }
                match &target_val {
                    Value::Map(m) => {
                        let entries = lock_map(m);
                        let vals: Vec<Value> = if method == "keys" {
                            entries.iter().map(|(k, _)| k.clone()).collect()
                        } else {
                            entries.iter().map(|(_, v)| v.clone()).collect()
                        };
                        Ok(Value::Array(vals))
                    }
                    other => Err(err(format!("{}() method expects map receiver, got {}", method, other.type_name()))),
                }
            }
            _ => Err(err(format!("{} has no method '{}' (strings support: len, trim, split, replace, contains, starts_with, ends_with, char_at, substring, index_of, parse_int, parse_float, is_empty; arrays support: len, push, pop, is_empty, reverse; maps support: len, is_empty, keys, values)", recv_ty, method))),
        }
    }

    fn check_mutable_root(&self, base: &Expr, env: &Env, what: &str) -> Result<(), MoroError> {
        match base {
            Expr::Ident(name, l2, c2) => {
                if env.is_mutable(name) == Some(false) {
                    return Err(MoroError::runtime_at(format!("{}() requires a mutable array: '{}' is immutable (declare it with 'let mut {}')", what, name, name), crate::error::Span::new(&self.path, *l2, *c2)));
                }
                Ok(())
            }
            Expr::SelfVal(l2, c2) => {
                if env.is_mutable("self") == Some(false) {
                    return Err(MoroError::runtime_at(format!("{}() requires a mutable array: 'self' is immutable (use a 'mut self' method)", what), crate::error::Span::new(&self.path, *l2, *c2)));
                }
                Ok(())
            }
            Expr::Field { target: inner, .. } => self.check_mutable_root(inner, env, what),
            Expr::Index { target: inner, .. } => self.check_mutable_root(inner, env, what),
            _ => Ok(()),
        }
    }

    fn collect_place_steps(&mut self, base: &Expr, env: &mut Env, steps: &mut Vec<PlaceStep>) -> Result<String, MoroError> {
        match base {
            Expr::Ident(name, _, _) => Ok(name.clone()),
            Expr::SelfVal(_, _) => Ok("self".to_string()),
            Expr::Field { target, field, line, col } => {
                let root = self.collect_place_steps(target, env, steps)?;
                steps.push(PlaceStep::Field(field.clone(), *line, *col));
                Ok(root)
            }
            Expr::Index { target, index, line, col } => {
                let root = self.collect_place_steps(target, env, steps)?;
                let idx_val = self.eval_expr(index, env)?;
                let idx = match idx_val {
                    Value::I64(n) => n,
                    Value::I32(n) => n as i64,
                    other => return Err(MoroError::runtime_at(format!("index must be an integer (i32 or i64), got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                steps.push(PlaceStep::Index(idx, *line, *col));
                Ok(root)
            }
            _ => Err(MoroError::runtime_at("assignment target must be a mutable variable, field, or index path".to_string(), crate::error::Span::new(&self.path, 0, 0))),
        }
    }

    fn validate_place_steps<'v>(&self, mut cur: &'v Value, steps: &[PlaceStep]) -> Result<&'v Value, MoroError> {
        for step in steps {
            match step {
                PlaceStep::Field(field, line, col) => {
                    match cur {
                        Value::Struct { name: sname, fields } => {
                            let avail: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                            match fields.iter().find(|(n, _)| n == field) {
                                Some((_, v)) => cur = v,
                                None => return Err(MoroError::runtime_at(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), crate::error::Span::new(&self.path, *line, *col))),
                            }
                        },
                        other => return Err(MoroError::runtime_at(format!("cannot access field '{}' on {}: expected a struct value", field, other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                    }
                }
                PlaceStep::Index(idx, line, col) => {
                    match cur {
                        Value::Array(items) => {
                            let i = if *idx < 0 { items.len() as i64 + idx } else { *idx };
                            if i < 0 || (i as usize) >= items.len() {
                                return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, items.len()), crate::error::Span::new(&self.path, *line, *col)));
                            }
                            cur = &items[i as usize];
                        }
                        Value::String(_) => return Err(MoroError::runtime_at("cannot assign to an index of a string: strings are immutable", crate::error::Span::new(&self.path, *line, *col))),
                        other => return Err(MoroError::runtime_at(format!("cannot index into {}: expected an array or string", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                    }
                }
            }
        }
        Ok(cur)
    }

    fn apply_place_steps<'e>(&self, env: &'e mut Env, root: &str, steps: &[PlaceStep]) -> Result<&'e mut Value, MoroError> {
        let mut cur: &mut Value = env.peek_mut(root, &self.path, 0, 0)?;
        for step in steps {
            match step {
                PlaceStep::Field(field, line, col) => {
                    cur = match cur {
                        Value::Struct { name: sname, fields } => {
                            let avail: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                            fields.iter_mut().find(|(n, _)| n == field).map(|(_, v)| v)
                                .ok_or_else(|| MoroError::runtime_at(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), crate::error::Span::new(&self.path, *line, *col)))?
                        }
                        other => return Err(MoroError::runtime_at(format!("cannot access field '{}' on {}: expected a struct value", field, other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                    };
                }
                PlaceStep::Index(idx, line, col) => {
                    cur = match cur {
                        Value::Array(items) => {
                            let i = if *idx < 0 { items.len() as i64 + idx } else { *idx };
                            if i < 0 || (i as usize) >= items.len() {
                                return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, items.len()), crate::error::Span::new(&self.path, *line, *col)));
                            }
                            &mut items[i as usize]
                        }
                        Value::String(_) => return Err(MoroError::runtime_at("cannot assign to an index of a string: strings are immutable", crate::error::Span::new(&self.path, *line, *col))),
                        other => return Err(MoroError::runtime_at(format!("cannot index into {}: expected an array or string", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                    };
                }
            }
        }
        Ok(cur)
    }

    fn place_steps_validated(&mut self, place: &Expr, env: &mut Env, line: usize, col: usize) -> Result<(String, Vec<PlaceStep>), MoroError> {
        let mut steps = Vec::new();
        let root = self.collect_place_steps(place, env, &mut steps)?;
        {
            let root_val = env.peek(&root, &self.path, line, col)?;
            self.validate_place_steps(root_val, &steps)?;
        }
        Ok((root, steps))
    }

    fn place_receiver(&mut self, place: &Expr, env: &mut Env, line: usize, col: usize) -> Result<(String, Vec<PlaceStep>, Value), MoroError> {
        let mut steps = Vec::new();
        let root = self.collect_place_steps(place, env, &mut steps)?;
        let recv = {
            let root_val = env.peek(&root, &self.path, line, col)?;
            self.validate_place_steps(root_val, &steps)?.clone()
        };
        Ok((root, steps, recv))
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &mut Env) -> Result<Flow, MoroError> {
        match stmt {
            Stmt::Let { name, mutable, ty, value, line, col } => {
                let mut v = self.eval_expr(value, env)?;
                if let Some(t) = ty {
                    v = coerce_to_type(v, t, Some(&crate::error::Span::new(&self.path, *line, *col)))?;
                }
                env.define(name.clone(), v, *mutable);
                Ok(Flow::Next)
            }
            Stmt::Assign { name, value, line, col } => {
                let v = self.eval_expr(value, env)?;
                env.assign(name, v, &self.path, *line, *col)?;
                Ok(Flow::Next)
            }
            Stmt::Block { block, .. } => self.exec_block(block, env),
            Stmt::IndexAssign { target, index, value, line, col } => {
                let mut steps = Vec::new();
                let root = self.collect_place_steps(target, env, &mut steps)?;
                {
                    let root_val = env.peek(&root, &self.path, *line, *col)?;
                    self.validate_place_steps(root_val, &steps)?;
                }
                let idx_val = self.eval_expr(index, env)?;
                let idx = match idx_val {
                    Value::I64(n) => n,
                    Value::I32(n) => n as i64,
                    other => return Err(MoroError::runtime_at(format!("index must be an integer (i32 or i64), got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                let new_val = self.eval_expr(value, env)?;
                let arr = self.apply_place_steps(env, &root, &steps)?;
                match arr {
                    Value::Array(items) => {
                        let i = if idx < 0 { items.len() as i64 + idx } else { idx };
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, items.len()), crate::error::Span::new(&self.path, *line, *col)));
                        }
                        items[i as usize] = new_val;
                    }
                    Value::String(_) => return Err(MoroError::runtime_at("cannot assign to an index of a string: strings are immutable", crate::error::Span::new(&self.path, *line, *col))),
                    other => return Err(MoroError::runtime_at(format!("cannot index into {}: expected an array or string", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
                Ok(Flow::Next)
            }
            Stmt::FieldAssign { target, field, value, line, col } => {
                let mut steps = Vec::new();
                let root = self.collect_place_steps(target, env, &mut steps)?;
                {
                    let root_val = env.peek(&root, &self.path, *line, *col)?;
                    self.validate_place_steps(root_val, &steps)?;
                }
                let new_val = self.eval_expr(value, env)?;
                let obj = self.apply_place_steps(env, &root, &steps)?;
                match obj {
                    Value::Struct { name: sname, fields } => {
                        let avail: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                        let f = fields.iter_mut().find(|(n, _)| n == field);
                        if let Some((_, fv)) = f {
                            *fv = new_val;
                        } else {
                            return Err(MoroError::runtime_at(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), crate::error::Span::new(&self.path, *line, *col)));
                        }
                    }
                    other => return Err(MoroError::runtime_at(format!("cannot access field '{}' on {}: expected a struct value", field, other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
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
            Stmt::If { cond, then_block, else_block, line, col } => {
                let c = self.eval_expr(cond, env)?;
                match c {
                    Value::Bool(true) => self.exec_block(then_block, env),
                    Value::Bool(false) => {
                        if let Some(eb) = else_block { self.exec_block(eb, env) } else { Ok(Flow::Next) }
                    }
                    other => Err(MoroError::runtime_at(format!("if condition must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Stmt::While { cond, body, line, col } => {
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
                        other => return Err(MoroError::runtime_at(format!("while condition must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                    }
                }
                Ok(Flow::Next)
            }
            Stmt::For { name, iter, body, line, col } => {
                let it_val = self.peek_value(iter, env)?;
                let items = match it_val {
                    Value::Array(items) => items,
                    other => return Err(MoroError::runtime_at(format!("for loop expects array, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                for item in items {
                    env.push();
                    env.define(name.clone(), item, false);
                    let mut flow = Flow::Next;
                    for stmt in &body.stmts {
                        flow = self.exec_stmt(stmt, env)?;
                        match flow {
                            Flow::Next => {}
                            Flow::Return(_) | Flow::Break | Flow::ContinueLoop => break,
                        }
                    }
                    env.pop();
                    match flow {
                        Flow::Next => {}
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Break => break,
                        Flow::ContinueLoop => continue,
                    }
                }
                Ok(Flow::Next)
            }
            Stmt::ForRange { name, start, end, inclusive, body, line, col } => {
                let sv = self.eval_expr(start, env)?;
                let ev = self.eval_expr(end, env)?;
                match (sv, ev) {
                    (Value::I32(mut i), Value::I32(endv)) => {
                        loop {
                            let cont = if *inclusive { i <= endv } else { i < endv };
                            if !cont { break; }
                            env.push();
                            env.define(name.clone(), Value::I32(i), false);
                            let mut flow = Flow::Next;
                            for stmt in &body.stmts {
                                flow = self.exec_stmt(stmt, env)?;
                                match flow {
                                    Flow::Next => {}
                                    Flow::Return(_) | Flow::Break | Flow::ContinueLoop => break,
                                }
                            }
                            env.pop();
                            match flow {
                                Flow::Return(v) => return Ok(Flow::Return(v)),
                                Flow::Break => break,
                                Flow::Next | Flow::ContinueLoop => {}
                            }
                            if *inclusive && i == endv { break; }
                            i += 1;
                        }
                    }
                    (Value::I64(mut i), Value::I64(endv)) => {
                        loop {
                            let cont = if *inclusive { i <= endv } else { i < endv };
                            if !cont { break; }
                            env.push();
                            env.define(name.clone(), Value::I64(i), false);
                            let mut flow = Flow::Next;
                            for stmt in &body.stmts {
                                flow = self.exec_stmt(stmt, env)?;
                                match flow {
                                    Flow::Next => {}
                                    Flow::Return(_) | Flow::Break | Flow::ContinueLoop => break,
                                }
                            }
                            env.pop();
                            match flow {
                                Flow::Return(v) => return Ok(Flow::Return(v)),
                                Flow::Break => break,
                                Flow::Next | Flow::ContinueLoop => {}
                            }
                            if *inclusive && i == endv { break; }
                            i += 1;
                        }
                    }
                    (a, b) => return Err(MoroError::runtime_at(format!("range bounds must be i32/i64 of same type, got {} and {}", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
                Ok(Flow::Next)
            }
            Stmt::Match { expr, arms, line, col } => {
                let scrutinee = self.eval_call_arg(expr, env)?;
                let scrutinee_ty = scrutinee.type_name();
                for (i, arm) in arms.iter().enumerate() {
                    let is_match = Self::pattern_matches(&arm.pattern, &scrutinee);
                    if is_match {
                        env.push();
                        Self::bind_pattern(&arm.pattern, &scrutinee, env);
                        if let Some(guard) = &arm.guard {
                            let g = self.eval_expr(guard, env)?;
                            match g {
                                Value::Bool(true) => {}
                                Value::Bool(false) => { env.pop(); continue; }
                                other => return Err(MoroError::runtime_at(format!("match guard must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                            }
                        }
                        let flow = self.exec_block(&arm.body, env)?;
                        env.pop();
                        return Ok(flow);
                    }
                    // not matched, keep scrutinee for next arm; last arm won't be reached if exhaustive
                    let _ = i;
                }
                Err(MoroError::runtime_at(format!("non-exhaustive match on {}", scrutinee_ty), crate::error::Span::new(&self.path, *line, *col)))
            }
        }
    }

    fn peek_value(&mut self, expr: &Expr, env: &mut Env) -> Result<Value, MoroError> {
        match expr {
            Expr::Ident(name, line, col) => Ok(env.peek(name, &self.path, *line, *col)?.clone()),
            Expr::SelfVal(line, col) => Ok(env.peek("self", &self.path, *line, *col)?.clone()),
            Expr::Field { target, field, line, col } => {
                let obj = self.peek_value(target, env)?;
                match obj {
                    Value::Struct { name: sname, fields } => {
                        let avail: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                        fields.into_iter().find(|(n, _)| n == field).map(|(_, v)| v)
                            .ok_or_else(|| MoroError::runtime_at(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), crate::error::Span::new(&self.path, *line, *col)))
                    }
                    other => Err(MoroError::runtime_at(format!("cannot access field '{}' on {}: expected a struct value", field, other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Expr::Index { target, index, line, col } => {
                let arr = self.peek_value(target, env)?;
                let idx_val = self.eval_expr(index, env)?;
                let idx = match idx_val {
                    Value::I64(n) => n,
                    Value::I32(n) => n as i64,
                    other => return Err(MoroError::runtime_at(format!("index must be an integer (i32 or i64), got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                match arr {
                    Value::Array(items) => {
                        let i = if idx < 0 { items.len() as i64 + idx } else { idx };
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, items.len()), crate::error::Span::new(&self.path, *line, *col)));
                        }
                        Ok(items[i as usize].clone())
                    }
                    Value::String(s) => {
                        let chars: Vec<char> = s.chars().collect();
                        let i = if idx < 0 { chars.len() as i64 + idx } else { idx };
                        if i < 0 || (i as usize) >= chars.len() {
                            return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, chars.len()), crate::error::Span::new(&self.path, *line, *col)));
                        }
                        Ok(Value::String(chars[i as usize].to_string()))
                    }
                    other => Err(MoroError::runtime_at(format!("cannot index into {}: expected an array or string", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            other => self.eval_expr(other, env),
        }
    }

    // Argument to a user-defined function/method: clone peekable lvalue roots
    // instead of moving them. The typechecker is the sole move-enforcer in the
    // `run` path (it runs before interpretation); runtime move checks in the
    // VM/C backends do not exist, so cloning here keeps all backends in sync
    // for programs the checker accepts (incl. Moro Checker read-only borrows).
    fn eval_call_arg(&mut self, expr: &Expr, env: &mut Env) -> Result<Value, MoroError> {
        match expr {
            Expr::Group(inner) => self.eval_call_arg(inner, env),
            Expr::Try { expr: inner, line, col } => {
                let v = self.eval_call_arg(inner, env)?;
                match v {
                    Value::ResultVal(Ok(i)) => Ok(*i),
                    Value::ResultVal(Err(e)) => Err(MoroError::return_signal(Value::ResultVal(Err(e)))),
                    Value::OptionVal(Some(i)) => Ok(*i),
                    Value::OptionVal(None) => Err(MoroError::return_signal(Value::OptionVal(None))),
                    other => Err(MoroError::runtime_at(format!("`?` expects Option or Result, got {}", other.type_name()), Span::new(&self.path, *line, *col))),
                }
            }
            _ => self.peek_value(expr, env),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &mut Env) -> Result<Value, MoroError> {
        match expr {
            Expr::Int(n, _, _) => Ok(Value::I64(*n)),
            Expr::Bool(b, _, _) => Ok(Value::Bool(*b)),
            Expr::Float(n, _, _) => Ok(Value::F64(*n)),
            Expr::String(s, _, _) => Ok(Value::String(s.clone())),
            Expr::InterpolatedString(parts, _, _) => {
                let mut out = String::new();
                for p in parts {
                    match p {
                        InterpPart::Lit(s) => out.push_str(s),
                        InterpPart::Expr(e) => {
                            let v = self.eval_call_arg(e, env)?;
                            out.push_str(&format!("{}", v));
                        }
                    }
                }
                Ok(Value::String(out))
            },
            Expr::Ident(name, line, col) => {
                let in_env = env.scopes.iter().rev().any(|scope| scope.contains_key(name.as_str()));
                if in_env {
                    env.get(name, &self.path, *line, *col)
                } else {
                    let key = self.resolve_fn_key(name);
                    match self.functions.get(&key) {
                        Some(f) => Ok(Value::Fn { func: Arc::new((**f).clone()), captures: vec![], origin: self.fn_origin.get(&key).cloned().unwrap_or_default() }),
                        None => env.get(name, &self.path, *line, *col),
                    }
                }
            }
            Expr::SelfVal(line, col) => env.get("self", &self.path, *line, *col),
            Expr::Group(e) => self.eval_expr(e, env),
            Expr::Array { elements, .. } => {
                let mut vals = Vec::new();
                for e in elements { vals.push(self.eval_expr(e, env)?); }
                Ok(Value::Array(vals))
            }
            Expr::Index { target, index, line, col } => {
                let arr = self.peek_value(target, env)?;
                let idx_val = self.eval_expr(index, env)?;
                let idx = match idx_val {
                    Value::I64(n) => n,
                    Value::I32(n) => n as i64,
                    other => return Err(MoroError::runtime_at(format!("index must be an integer (i32 or i64), got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                match arr {
                    Value::Array(items) => {
                        let i = if idx < 0 { items.len() as i64 + idx } else { idx };
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, items.len()), crate::error::Span::new(&self.path, *line, *col)));
                        }
                        Ok(items[i as usize].clone())
                    }
                    Value::String(s) => {
                        let chars: Vec<char> = s.chars().collect();
                        let i = if idx < 0 { chars.len() as i64 + idx } else { idx };
                        if i < 0 || (i as usize) >= chars.len() {
                            return Err(MoroError::runtime_at(format!("index out of bounds: {} for len {}", idx, chars.len()), crate::error::Span::new(&self.path, *line, *col)));
                        }
                        Ok(Value::String(chars[i as usize].to_string()))
                    }
                    other => Err(MoroError::runtime_at(format!("cannot index into {}: expected an array or string", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Expr::Field { target, field, line, col } => {
                let obj = match target.as_ref() {
                    Expr::Ident(name, l2, c2) => env.peek(name, &self.path, *l2, *c2)?.clone(),
                    Expr::SelfVal(l2, c2) => env.peek("self", &self.path, *l2, *c2)?.clone(),
                    _ => self.eval_expr(target, env)?,
                };
                match obj {
                    Value::Struct { name: sname, fields } => {
                        let avail: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
                        let fv = fields.into_iter().find(|(n, _)| n == field).map(|(_, v)| v);
                        match fv {
                            Some(v) => Ok(v),
                            None => Err(MoroError::runtime_at(format!("struct '{}' has no field '{}' (available fields: {})", sname, field, avail.join(", ")), crate::error::Span::new(&self.path, *line, *col))),
                        }
                    }
                    other => Err(MoroError::runtime_at(format!("cannot access field '{}' on {}: expected a struct value", field, other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Expr::EnumConstruct { enum_name, variant, fields, .. } => {
                let mut vals = Vec::new();
                for fexpr in fields {
                    vals.push(self.eval_expr(fexpr, env)?);
                }
                Ok(Value::Enum { name: enum_name.clone(), variant: variant.clone(), fields: vals })
            }
            Expr::StructLit { module, name, fields, .. } => {
                let mut vals = Vec::new();
                for (fname, fexpr) in fields {
                    vals.push((fname.clone(), self.eval_expr(fexpr, env)?));
                }
                let sname = if let Some(m) = module { format!("{}::{}", m, name) } else { name.clone() };
                Ok(Value::Struct { name: sname, fields: vals })
            }
            Expr::Try { expr, line, col } => {
                let v = self.eval_expr(expr, env)?;
                match v {
                    Value::ResultVal(Ok(inner)) => Ok(*inner),
                    Value::ResultVal(Err(e)) => Err(MoroError::return_signal(Value::ResultVal(Err(e)))),
                    Value::OptionVal(Some(inner)) => Ok(*inner),
                    Value::OptionVal(None) => Err(MoroError::return_signal(Value::OptionVal(None))),
                    other => Err(MoroError::runtime_at(format!("`?` expects Option or Result, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Expr::IfExpr { cond, then_block, else_block, line, col } => {
                let c = self.eval_expr(cond, env)?;
                let b = match c {
                    Value::Bool(b) => b,
                    other => return Err(MoroError::runtime_at(format!("if condition must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                };
                if b { self.eval_block_value(then_block, env) } else { self.eval_block_value(else_block, env) }
            }
            Expr::Block { block, .. } => self.eval_block_value(block, env),
            Expr::Match { expr, arms, line, col } => self.eval_match(expr, arms, env, *line, *col),
            Expr::Unary { op, expr, line, col } => {
                let v = self.eval_expr(expr, env)?;
                match (op, v) {
                    (UnaryOp::Neg, Value::I64(n)) => Ok(Value::I64(n.wrapping_neg())),
                    (UnaryOp::Neg, Value::I32(n)) => Ok(Value::I64((n as i64).wrapping_neg())),
                    (UnaryOp::Neg, Value::F64(n)) => Ok(Value::F64(-n)),
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (op, v) => Err(MoroError::runtime_at(format!("invalid unary op '{}' for {}", if matches!(op, UnaryOp::Neg) { "-" } else { "!" }, v.type_name()), crate::error::Span::new(&self.path, *line, *col))),
                }
            }
            Expr::Binary { op, left, right, line, col } => self.eval_binary_expr(op, left, right, env, *line, *col),
            Expr::Lambda { params, ret_ty, body, line, col } => {
                let func = Arc::new(Function {
                    is_pub: false,
                    name: "<lambda>".to_string(),
                    type_params: Vec::new(),
                    params: params.clone(),
                    return_type: ret_ty.clone(),
                    body: Block { stmts: body.clone() },
                    line: *line,
                    col: *col,
                });
                let mut captures: Vec<(String, Value, bool)> = Vec::new();
                for scope in &env.scopes {
                    for (cname, binding) in scope.iter() {
                        if let Some(v) = &binding.value {
                            captures.push((cname.clone(), deep_clone_value(v), binding.mutable));
                        }
                    }
                }
                Ok(Value::Fn { func, captures, origin: self.cur_origin().to_string() })
            }
            Expr::Invoke { callee, args, line, col } => {
                let callee_val = self.eval_expr(callee, env)?;
                match callee_val {
                    Value::Fn { func, captures, origin } => {
                        let mut vals = Vec::new();
                        for a in args {
                            vals.push(self.eval_expr(a, env)?);
                        }
                        self.call_closure(&func, &captures, &origin, vals, Some(Span::new(&self.path, *line, *col)))
                    }
                    other => Err(MoroError::runtime_at(
                        format!("cannot call non-function value of type {}", other.type_name()),
                        Span::new(&self.path, *line, *col),
                    )),
                }
            }
            Expr::Call { module, callee, args, line, col } => self.eval_call(module, callee, args, env, *line, *col),
            Expr::MethodCall { target, method, args, line, col } => self.eval_method_call(target, method, args, env, *line, *col),
        }
    }

    fn bind_pattern(pat: &Pattern, v: &Value, env: &mut Env) {
        match (pat, v) {
            (Pattern::Bind(name, _, _), _) => env.define(name.clone(), v.clone(), false),
            (Pattern::Some(name, _, _), Value::OptionVal(Some(inner))) => env.define(name.clone(), (**inner).clone(), false),
            (Pattern::Ok(name, _, _), Value::ResultVal(Ok(inner))) => env.define(name.clone(), (**inner).clone(), false),
            (Pattern::Err(name, _, _), Value::ResultVal(Err(inner))) => env.define(name.clone(), (**inner).clone(), false),
            (Pattern::Enum { fields, .. }, Value::Enum { fields: fs, .. }) => {
                for (sub, fv) in fields.iter().zip(fs.iter()) { Self::bind_pattern(sub, fv, env); }
            }
            (Pattern::Struct { fields, .. }, Value::Struct { fields: fs, .. }) => {
                for (fname, sub) in fields {
                    if let Some((_, fv)) = fs.iter().find(|(n, _)| n == fname) { Self::bind_pattern(sub, fv, env); }
                }
            }
            _ => {}
        }
    }

    fn pattern_matches(pat: &Pattern, v: &Value) -> bool {
        match (pat, v) {
            (Pattern::Wildcard(_, _), _) | (Pattern::Bind(_, _, _), _) => true,
            (Pattern::Enum { enum_name, variant, fields, .. }, Value::Enum { name, variant: vn, fields: fs }) => {
                name_suffix_eq(enum_name, name) && variant == vn && fields.len() == fs.len()
                    && fields.iter().zip(fs.iter()).all(|(sub, fv)| Self::pattern_matches(sub, fv))
            }
            (Pattern::Struct { name, fields, .. }, Value::Struct { name: sn, fields: fs }) => {
                name == sn && fields.iter().all(|(fname, sub)| fs.iter().find(|(n, _)| n == fname).map(|(_, fv)| Self::pattern_matches(sub, fv)).unwrap_or(false))
            }
            (Pattern::None(_, _), Value::OptionVal(None)) => true,
            (Pattern::Some(_, _, _), Value::OptionVal(Some(_))) => true,
            (Pattern::Ok(_, _, _), Value::ResultVal(Ok(_))) => true,
            (Pattern::Err(_, _, _), Value::ResultVal(Err(_))) => true,
            (Pattern::Int(x, _, _), Value::I32(a)) => *a as i64 == *x,
            (Pattern::Int(x, _, _), Value::I64(a)) => *a == *x,
            (Pattern::Str(s, _, _), Value::String(a)) => a == s,
            (Pattern::Bool(b, _, _), Value::Bool(a)) => a == b,
            _ => false,
        }
    }

    #[inline(never)]
    fn eval_match(&mut self, expr: &Expr, arms: &[MatchExprArm], env: &mut Env, line: usize, col: usize) -> Result<Value, MoroError> {
        let scrutinee = self.eval_call_arg(expr, env)?;
        let scrutinee_ty = scrutinee.type_name();
        for arm in arms {
            let is_match = Self::pattern_matches(&arm.pattern, &scrutinee);
            if is_match {
                env.push();
                Self::bind_pattern(&arm.pattern, &scrutinee, env);
                if let Some(guard) = &arm.guard {
                    let g = self.eval_expr(guard, env)?;
                    match g {
                        Value::Bool(true) => {}
                        Value::Bool(false) => { env.pop(); continue; }
                        other => return Err(MoroError::runtime_at(format!("match guard must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                let result = self.eval_expr(&arm.body, env)?;
                env.pop();
                return Ok(result);
            }
        }
        Err(MoroError::runtime_at(format!("non-exhaustive match on {}", scrutinee_ty), crate::error::Span::new(&self.path, line, col)))
    }

    #[inline(never)]
    fn eval_binary_expr(&mut self, op: &BinaryOp, left: &Expr, right: &Expr, env: &mut Env, line: usize, col: usize) -> Result<Value, MoroError> {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let l = self.eval_expr(left, env)?;
            let lb = match l {
                Value::Bool(b) => b,
                other => return Err(MoroError::runtime_at(format!("logical operator requires bool, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
            if matches!(op, BinaryOp::And) && !lb { return Ok(Value::Bool(false)); }
            if matches!(op, BinaryOp::Or) && lb { return Ok(Value::Bool(true)); }
            let r = self.eval_expr(right, env)?;
            match r {
                Value::Bool(b) => Ok(Value::Bool(b)),
                other => Err(MoroError::runtime_at(format!("logical operator requires bool, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else {
            let l = self.eval_call_arg(left, env)?;
            let r = self.eval_call_arg(right, env)?;
            eval_binary(*op, l, r, &self.path, line, col)
        }
    }

    #[inline(never)]
    fn eval_call(&mut self, module: &Option<String>, callee: &str, args: &[Expr], env: &mut Env, line: usize, col: usize) -> Result<Value, MoroError> {
        if module.is_none() && env.scopes.iter().rev().any(|scope| scope.contains_key(callee)) {
            let fv = env.peek(callee, &self.path, line, col)?.clone();
            return match fv {
                Value::Fn { func, captures, origin } => {
                    let mut vals = Vec::new();
                    for a in args {
                        vals.push(self.eval_expr(a, env)?);
                    }
                    self.call_closure(&func, &captures, &origin, vals, Some(Span::new(&self.path, line, col)))
                }
                other => Err(MoroError::runtime_at(
                    format!("'{}' is not a function (got {})", callee, other.type_name()),
                    Span::new(&self.path, line, col),
                )),
            };
        }
        // User-defined functions shadow builtins with the same name.
        if module.is_none() {
            let key = self.resolve_fn_key(callee);
            if self.functions.contains_key(&key) {
                let mut vals = Vec::new();
                for a in args { vals.push(self.eval_call_arg(a, env)?); }
                return self.call_function(&key, vals, Some(crate::error::Span::new(&self.path, line, col)));
            }
        }
        if matches!(callee, "print" | "len" | "clone" | "push" | "pop" | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "ok_or" | "unwrap" | "expect"
            | "read_file" | "write_file" | "file_exists" | "args" | "env_get" | "read_line" | "exit" | "panic" | "assert"
            | "abs" | "min" | "max" | "clamp" | "sign" | "pow" | "to_string" | "contains" | "starts_with" | "ends_with"
            | "trim" | "replace" | "split" | "join" | "char_at" | "substring" | "index_of" | "parse_int" | "map_new" | "map_insert" | "map_get" | "map_contains" | "map_remove" | "sort" | "sqrt" | "Some" | "None" | "Ok" | "Err" | "parse_float" | "is_empty" | "map_keys" | "map_values" | "reverse" | "to_upper" | "to_lower" | "repeat") {
            return self.eval_builtin(callee, args, env, line, col);
        }
        let mut vals = Vec::new();
        for a in args { vals.push(self.eval_call_arg(a, env)?); }
        let lookup = if let Some(m) = module { self.resolve_qualified(&format!("{}::{}", m, callee)) } else { callee.to_string() };
        self.call_function(&lookup, vals, Some(crate::error::Span::new(&self.path, line, col)))
    }

    #[inline(never)]
    fn eval_builtin(&mut self, callee: &str, args: &[Expr], env: &mut Env, line: usize, col: usize) -> Result<Value, MoroError> {
        if callee == "print" {
            let mut vals = Vec::new();
            for a in args {
                vals.push(self.peek_value(a, env)?);
            }
            for (i, v) in vals.iter().enumerate() {
                if i > 0 { print!(" "); }
                print!("{}", v);
            }
            println!();
            return Ok(Value::Unit);
        }
        if callee == "len" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("len() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let v = self.peek_value(&args[0], env)?;
            return match v {
                Value::Array(items) => Ok(Value::I64(items.len() as i64)),
                Value::Map(m) => Ok(Value::I64(lock_map(&m).len() as i64)),
                Value::String(s) => Ok(Value::I64(s.chars().count() as i64)),
                other => Err(MoroError::runtime_at(format!("len() expects array or string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
        }
        if callee == "clone" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("clone() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let v = self.peek_value(&args[0], env)?;
            return Ok(deep_clone_value(&v));
        }
        if callee == "map_new" {
            if !args.is_empty() {
                return Err(MoroError::runtime_at(format!("map_new() expects no args, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            return Ok(Value::Map(Arc::new(Mutex::new(Vec::new()))));
        }
        if callee == "map_insert" {
            if args.len() != 3 {
                return Err(MoroError::runtime_at(format!("map_insert() expects 3 args, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            return match &args[0] {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    self.check_mutable_root(&args[0], env, "map_insert")?;
                    let (root, steps) = self.place_steps_validated(&args[0], env, line, col)?;
                    let key = self.eval_expr(&args[1], env)?;
                    let val = self.eval_expr(&args[2], env)?;
                    let place = self.apply_place_steps(env, &root, &steps)?;
                    match place {
                        Value::Map(m) => {
                            let mut entries = lock_map_mut(m);
                            if let Some(e) = entries.iter_mut().find(|(k, _)| map_key_eq(k, &key)) { e.1 = val; } else { entries.push((key, val)); }
                            Ok(Value::Unit)
                        }
                        other => Err(MoroError::runtime_at(format!("map_insert() expects map, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                _ => Err(MoroError::runtime_at("map_insert() first argument must be a mutable map variable, field, or index path", crate::error::Span::new(&self.path, line, col))),
            }
        }
        if callee == "map_get" || callee == "map_contains" || callee == "map_remove" {
            if args.len() != 2 {
                return Err(MoroError::runtime_at(format!("{}() expects 2 args, got {}", callee, args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let m = self.peek_value(&args[0], env)?;
            let key = self.eval_expr(&args[1], env)?;
            return match m {
                Value::Map(rc) => {
                    if callee == "map_remove" {
                        let mut entries = lock_map_mut(&rc);
                        match entries.iter().position(|(k, _)| map_key_eq(k, &key)) {
                            Some(idx) => Ok(Value::OptionVal(Some(Box::new(entries.remove(idx).1)))),
                            None => Ok(Value::OptionVal(None)),
                        }
                    } else if callee == "map_contains" {
                        Ok(Value::Bool(lock_map(&rc).iter().any(|(k, _)| map_key_eq(k, &key))))
                    } else {
                        let found = lock_map(&rc).iter().find(|(k, _)| map_key_eq(k, &key)).map(|(_, v)| Box::new(v.clone()));
                        Ok(Value::OptionVal(found))
                    }
                }
                other => Err(MoroError::runtime_at(format!("{}() expects map, got {}", callee, other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        }
        if callee == "sort" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("sort() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            return match &args[0] {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    self.check_mutable_root(&args[0], env, "sort")?;
                    let (root, steps) = self.place_steps_validated(&args[0], env, line, col)?;
                    let arr = self.apply_place_steps(env, &root, &steps)?;
                    match arr {
                        Value::Array(items) => {
                            items.sort_by(|a, b| {
                                let an = matches!(a, Value::F64(x) if x.is_nan());
                                let bn = matches!(b, Value::F64(x) if x.is_nan());
                                if an && bn { return std::cmp::Ordering::Equal; }
                                if an { return std::cmp::Ordering::Greater; }
                                if bn { return std::cmp::Ordering::Less; }
                                match (a, b) {
                                (Value::String(x), Value::String(y)) => x.cmp(y),
                                _ => match (as_i64(a), as_i64(b)) {
                                    (Some(x), Some(y)) => x.cmp(&y),
                                    _ => match (as_f64(a), as_f64(b)) {
                                        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                                        _ => format!("{}", a).cmp(&format!("{}", b)),
                                    },
                                },
                                }
                            });
                            Ok(Value::Unit)
                        }
                        other => Err(MoroError::runtime_at(format!("sort() expects array, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                _ => Err(MoroError::runtime_at("sort() first argument must be a mutable array variable, field, or index path", crate::error::Span::new(&self.path, line, col))),
            }
        }
        if callee == "sqrt" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("sqrt() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let v = self.eval_expr(&args[0], env)?;
            return match &v {
                Value::I32(n) => Ok(Value::F64((*n as f64).sqrt())),
                Value::I64(n) => Ok(Value::F64((*n as f64).sqrt())),
                Value::F64(n) => Ok(Value::F64(n.sqrt())),
                other => Err(MoroError::runtime_at(format!("sqrt() expects a number, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
        }
        if callee == "is_empty" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("is_empty() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let v = self.peek_value(&args[0], env)?;
            return match &v {
                Value::Array(items) => Ok(Value::Bool(items.is_empty())),
                Value::Map(m) => Ok(Value::Bool(lock_map(m).is_empty())),
                Value::String(s) => Ok(Value::Bool(s.is_empty())),
                other => Err(MoroError::runtime_at(format!("is_empty() expects array, string or map, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
        }
        if callee == "map_keys" || callee == "map_values" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("{}() expects 1 arg, got {}", callee, args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            let m = self.peek_value(&args[0], env)?;
            return match &m {
                Value::Map(rc) => {
                    let entries = lock_map(rc);
                    let vals: Vec<Value> = if callee == "map_keys" {
                        entries.iter().map(|(k, _)| k.clone()).collect()
                    } else {
                        entries.iter().map(|(_, v)| v.clone()).collect()
                    };
                    Ok(Value::Array(vals))
                }
                other => Err(MoroError::runtime_at(format!("{}() expects map, got {}", callee, other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
        }
        if callee == "reverse" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("reverse() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            return match &args[0] {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    self.check_mutable_root(&args[0], env, "reverse")?;
                    let (root, steps) = self.place_steps_validated(&args[0], env, line, col)?;
                    let arr = self.apply_place_steps(env, &root, &steps)?;
                    match arr {
                        Value::Array(items) => { items.reverse(); Ok(Value::Unit) }
                        other => Err(MoroError::runtime_at(format!("reverse() expects array, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                _ => Err(MoroError::runtime_at("reverse() first argument must be a mutable array variable, field, or index path", crate::error::Span::new(&self.path, line, col))),
            }
        }
        if callee == "push" {
            if args.len() != 2 {
                return Err(MoroError::runtime_at(format!("push() expects 2 args, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            match &args[0] {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    self.check_mutable_root(&args[0], env, "push")?;
                    let (root, steps) = self.place_steps_validated(&args[0], env, line, col)?;
                    let val = self.eval_expr(&args[1], env)?;
                    let arr = self.apply_place_steps(env, &root, &steps)?;
                    match arr {
                        Value::Array(items) => { items.push(val); Ok(Value::Unit) }
                        other => Err(MoroError::runtime_at(format!("push() expects array, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                _ => Err(MoroError::runtime_at("push() first argument must be a mutable array variable, field, or index path", crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "pop" {
            if args.len() != 1 {
                return Err(MoroError::runtime_at(format!("pop() expects 1 arg, got {}", args.len()), crate::error::Span::new(&self.path, line, col)));
            }
            match &args[0] {
                Expr::Ident(_, _, _) | Expr::SelfVal(_, _) | Expr::Field { .. } | Expr::Index { .. } => {
                    self.check_mutable_root(&args[0], env, "pop")?;
                    let (root, steps) = self.place_steps_validated(&args[0], env, line, col)?;
                    let arr = self.apply_place_steps(env, &root, &steps)?;
                    match arr {
                        Value::Array(items) => Ok(Value::OptionVal(items.pop().map(Box::new))),
                        other => Err(MoroError::runtime_at(format!("pop() expects array, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
                    }
                }
                _ => Err(MoroError::runtime_at("pop() first argument must be a mutable array variable, field, or index path", crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "is_some" {
            if args.len() != 1 { return Err(MoroError::runtime_at("is_some() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.peek_value(&args[0], env)?;
            match v { Value::OptionVal(Some(_)) => Ok(Value::Bool(true)), Value::OptionVal(None) => Ok(Value::Bool(false)), other => Err(MoroError::runtime_at(format!("is_some() expects Option, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
        } else if callee == "is_none" {
            if args.len() != 1 { return Err(MoroError::runtime_at("is_none() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.peek_value(&args[0], env)?;
            match v { Value::OptionVal(Some(_)) => Ok(Value::Bool(false)), Value::OptionVal(None) => Ok(Value::Bool(true)), other => Err(MoroError::runtime_at(format!("is_none() expects Option, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
        } else if callee == "is_ok" {
            if args.len() != 1 { return Err(MoroError::runtime_at("is_ok() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.peek_value(&args[0], env)?;
            match v { Value::ResultVal(Ok(_)) => Ok(Value::Bool(true)), Value::ResultVal(Err(_)) => Ok(Value::Bool(false)), other => Err(MoroError::runtime_at(format!("is_ok() expects Result, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
        } else if callee == "is_err" {
            if args.len() != 1 { return Err(MoroError::runtime_at("is_err() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.peek_value(&args[0], env)?;
            match v { Value::ResultVal(Ok(_)) => Ok(Value::Bool(false)), Value::ResultVal(Err(_)) => Ok(Value::Bool(true)), other => Err(MoroError::runtime_at(format!("is_err() expects Result, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
        } else if callee == "unwrap_or" {
            if args.len() != 2 { return Err(MoroError::runtime_at("unwrap_or() expects 2 args", crate::error::Span::new(&self.path, line, col))); }
            let opt = self.eval_expr(&args[0], env)?;
            let def = self.eval_expr(&args[1], env)?;
            match opt {
                Value::OptionVal(Some(inner)) => Ok(*inner),
                Value::OptionVal(None) => Ok(def),
                other => Err(MoroError::runtime_at(format!("unwrap_or() expects Option, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "ok_or" {
            if args.len() != 2 { return Err(MoroError::runtime_at("ok_or() expects 2 args (option, err)", crate::error::Span::new(&self.path, line, col))); }
            let opt = self.eval_expr(&args[0], env)?;
            let err = self.eval_expr(&args[1], env)?;
            match opt {
                Value::OptionVal(Some(inner)) => Ok(Value::ResultVal(Ok(inner))),
                Value::OptionVal(None) => Ok(Value::ResultVal(Err(Box::new(err)))),
                other => Err(MoroError::runtime_at(format!("ok_or() expects Option, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "unwrap" {
            if args.len() != 1 { return Err(MoroError::runtime_at("unwrap() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            match v {
                Value::OptionVal(Some(inner)) => Ok(*inner),
                Value::OptionVal(None) => Err(MoroError::runtime_at("unwrap() called on None", crate::error::Span::new(&self.path, line, col))),
                Value::ResultVal(Ok(inner)) => Ok(*inner),
                Value::ResultVal(Err(e)) => Err(MoroError::runtime_at(format!("unwrap() called on Err({})", e), crate::error::Span::new(&self.path, line, col))),
                other => Err(MoroError::runtime_at(format!("unwrap() expects Option or Result, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "expect" {
            if args.len() != 2 { return Err(MoroError::runtime_at("expect() expects 2 args (value, msg)", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            let msg = self.eval_call_arg(&args[1], env)?;
            let msg = match msg { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("expect() msg must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            match v {
                Value::OptionVal(Some(inner)) => Ok(*inner),
                Value::OptionVal(None) => Err(MoroError::runtime_at(format!("expect(): {}", msg), crate::error::Span::new(&self.path, line, col))),
                Value::ResultVal(Ok(inner)) => Ok(*inner),
                Value::ResultVal(Err(e)) => Err(MoroError::runtime_at(format!("expect(): {}: Err({})", msg, e), crate::error::Span::new(&self.path, line, col))),
                other => Err(MoroError::runtime_at(format!("expect() expects Option or Result, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "read_file" {
            if args.len() != 1 { return Err(MoroError::runtime_at("read_file() expects 1 arg (path)", crate::error::Span::new(&self.path, line, col))); }
            let p = self.eval_call_arg(&args[0], env)?;
            let p = match p { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("read_file() path must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            match fs::read_to_string(&p) {
                Ok(s) => Ok(Value::ResultVal(Ok(Box::new(Value::String(s))))),
                Err(e) => {
                    let msg = if e.kind() == std::io::ErrorKind::InvalidData { "stream did not contain valid UTF-8".to_string() } else { "cannot open file".to_string() };
                    Ok(Value::ResultVal(Err(Box::new(Value::String(msg)))))
                }
            }
        } else if callee == "write_file" {
            if args.len() != 2 { return Err(MoroError::runtime_at("write_file() expects 2 args (path, content)", crate::error::Span::new(&self.path, line, col))); }
            let p = self.eval_call_arg(&args[0], env)?;
            let c = self.eval_call_arg(&args[1], env)?;
            let p = match p { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("write_file() path must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            let c = match c { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("write_file() content must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            match fs::write(&p, c) {
                Ok(_) => Ok(Value::ResultVal(Ok(Box::new(Value::Bool(true))))),
                Err(_) => Ok(Value::ResultVal(Err(Box::new(Value::String("cannot open file for writing".to_string()))))),
            }
        } else if callee == "file_exists" {
            if args.len() != 1 { return Err(MoroError::runtime_at("file_exists() expects 1 arg (path)", crate::error::Span::new(&self.path, line, col))); }
            let p = self.eval_call_arg(&args[0], env)?;
            let p = match p { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("file_exists() path must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            Ok(Value::Bool(std::path::Path::new(&p).exists()))
        } else if callee == "args" {
            if !args.is_empty() { return Err(MoroError::runtime_at("args() expects no args", crate::error::Span::new(&self.path, line, col))); }
            Ok(Value::Array(self.program_args.iter().map(|s| Value::String(s.clone())).collect()))
        } else if callee == "env_get" {
            if args.len() != 1 { return Err(MoroError::runtime_at("env_get() expects 1 arg (name)", crate::error::Span::new(&self.path, line, col))); }
            let n = self.eval_call_arg(&args[0], env)?;
            let n = match n { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("env_get() name must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            match std::env::var(&n) {
                Ok(v) => Ok(Value::OptionVal(Some(Box::new(Value::String(v))))),
                Err(_) => Ok(Value::OptionVal(None)),
            }
        } else if callee == "read_line" {
            if !args.is_empty() { return Err(MoroError::runtime_at("read_line() expects no args", crate::error::Span::new(&self.path, line, col))); }
            let mut line = String::new();
            match std::io::stdin().read_line(&mut line) {
                Ok(0) => Ok(Value::ResultVal(Err(Box::new(Value::String("EOF".to_string()))))),
                Ok(_) => {
                    if line.ends_with('\n') { line.pop(); if line.ends_with('\r') { line.pop(); } }
                    Ok(Value::ResultVal(Ok(Box::new(Value::String(line)))))
                }
                Err(e) => Ok(Value::ResultVal(Err(Box::new(Value::String(e.to_string()))))),
            }
        } else if callee == "exit" {
            if args.len() != 1 { return Err(MoroError::runtime_at("exit() expects 1 arg (code)", crate::error::Span::new(&self.path, line, col))); }
            let c = self.eval_expr(&args[0], env)?;
            let code = match c { Value::I32(n) => n, Value::I64(n) => n as i32, other => return Err(MoroError::runtime_at(format!("exit() code must be i32/i64, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            std::process::exit(code);
        } else if callee == "panic" {
            if args.len() != 1 { return Err(MoroError::runtime_at("panic() expects 1 arg (msg)", crate::error::Span::new(&self.path, line, col))); }
            let m = self.eval_expr(&args[0], env)?;
            let msg = match m { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("panic() message must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            Err(MoroError::runtime_at(msg, crate::error::Span::new(&self.path, line, col)))
        } else if callee == "assert" {
            if args.len() != 1 && args.len() != 2 { return Err(MoroError::runtime_at("assert() expects 1 or 2 args (cond, msg?)", crate::error::Span::new(&self.path, line, col))); }
            let cond = self.eval_expr(&args[0], env)?;
            let ok = match cond { Value::Bool(b) => b, other => return Err(MoroError::runtime_at(format!("assert() condition must be bool, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) };
            // Evaluate the message eagerly, matching VM/C argument evaluation
            // (side effects in the message expression happen even when cond is true).
            let msg = if args.len() == 2 {
                let m = self.eval_call_arg(&args[1], env)?;
                match m { Value::String(s) => s, other => return Err(MoroError::runtime_at(format!("assert() message must be string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
            } else { "assertion failed".to_string() };
            if !ok {
                return Err(MoroError::runtime_at(msg, crate::error::Span::new(&self.path, line, col)));
            }
            Ok(Value::Unit)
        } else if callee == "abs" {
            if args.len() != 1 { return Err(MoroError::runtime_at("abs() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            match v {
                Value::I32(n) => Ok(if n == i32::MIN { Value::I64(2147483648) } else { Value::I32(n.wrapping_abs()) }),
                Value::I64(n) => Ok(Value::I64(n.wrapping_abs())),
                Value::F64(n) => Ok(Value::F64(n.abs())),
                other => Err(MoroError::runtime_at(format!("abs() expects i32, i64 or f64, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "min" || callee == "max" {
            if args.len() != 2 { return Err(MoroError::runtime_at(format!("{}() expects 2 args", callee), crate::error::Span::new(&self.path, line, col))); }
            let a = self.eval_expr(&args[0], env)?;
            let b = self.eval_expr(&args[1], env)?;
            if matches!(a, Value::F64(_)) || matches!(b, Value::F64(_)) {
                return match (as_f64(&a), as_f64(&b)) {
                    (Some(x), Some(y)) => Ok(Value::F64(if callee == "min" { x.min(y) } else { x.max(y) })),
                    _ => Err(MoroError::runtime_at(format!("{}() expects two numbers (i32, i64 or f64; same kind unless one is f64), got {} and {}", callee, a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
                };
            }
            match (a, b) {
                (Value::I32(x), Value::I32(y)) => Ok(Value::I32(if callee == "min" { x.min(y) } else { x.max(y) })),
                (Value::I64(x), Value::I64(y)) => Ok(Value::I64(if callee == "min" { x.min(y) } else { x.max(y) })),
                (Value::I32(x), Value::I64(y)) => Ok(Value::I64(if callee == "min" { (x as i64).min(y) } else { (x as i64).max(y) })),
                (Value::I64(x), Value::I32(y)) => Ok(Value::I64(if callee == "min" { x.min(y as i64) } else { x.max(y as i64) })),
                (x, y) => Err(MoroError::runtime_at(format!("{}() expects two numbers (i32, i64 or f64; same kind unless one is f64), got {} and {}", callee, x.type_name(), y.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "clamp" {
            if args.len() != 3 { return Err(MoroError::runtime_at("clamp() expects 3 args (x, lo, hi)", crate::error::Span::new(&self.path, line, col))); }
            let x = self.eval_expr(&args[0], env)?;
            let lo = self.eval_expr(&args[1], env)?;
            let hi = self.eval_expr(&args[2], env)?;
            if matches!(x, Value::F64(_)) || matches!(lo, Value::F64(_)) || matches!(hi, Value::F64(_)) {
                return match (as_f64(&x), as_f64(&lo), as_f64(&hi)) {
                    (Some(x), Some(lo), Some(hi)) => Ok(Value::F64(x.max(lo).min(hi))),
                    _ => Err(MoroError::runtime_at(format!("clamp() expects three numbers (i32, i64 or f64; same kind unless one is f64), got {}, {}, {}", x.type_name(), lo.type_name(), hi.type_name()), crate::error::Span::new(&self.path, line, col))),
                };
            }
            match (x, lo, hi) {
                (Value::I32(x), Value::I32(lo), Value::I32(hi)) => Ok(Value::I32(x.max(lo).min(hi))),
                (Value::I64(x), Value::I64(lo), Value::I64(hi)) => Ok(Value::I64(x.max(lo).min(hi))),
                (a, b, c) => match (as_i64(&a), as_i64(&b), as_i64(&c)) {
                    (Some(xv), Some(lov), Some(hiv)) => Ok(Value::I64(xv.max(lov).min(hiv))),
                    _ => Err(MoroError::runtime_at(format!("clamp() expects three numbers (i32, i64 or f64; same kind unless one is f64), got {}, {}, {}", a.type_name(), b.type_name(), c.type_name()), crate::error::Span::new(&self.path, line, col))),
                },
            }
        } else if callee == "sign" {
            if args.len() != 1 { return Err(MoroError::runtime_at("sign() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            match v {
                Value::I32(n) => Ok(Value::I32(n.signum())),
                Value::I64(n) => Ok(Value::I64(n.signum())),
                Value::F64(n) => Ok(Value::F64(if n > 0.0 { 1.0 } else if n < 0.0 { -1.0 } else { 0.0 })),
                other => Err(MoroError::runtime_at(format!("sign() expects i32, i64 or f64, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "pow" {
            if args.len() != 2 { return Err(MoroError::runtime_at("pow() expects 2 args (base, exp)", crate::error::Span::new(&self.path, line, col))); }
            let base = self.eval_expr(&args[0], env)?;
            let exp = self.eval_expr(&args[1], env)?;
            let (bp, ep) = match (&base, &exp) {
                (Value::I32(b), Value::I32(e)) => (*b as i64, *e as i64),
                (Value::I64(b), Value::I64(e)) => (*b, *e),
                (Value::I32(b), Value::I64(e)) => (*b as i64, *e),
                (Value::I64(b), Value::I32(e)) => (*b, *e as i64),
                (a, b) => return Err(MoroError::runtime_at(format!("pow() expects two i32 or two i64, got {} and {}", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
            if ep < 0 { return Err(MoroError::runtime_at("pow() exponent must be >= 0", crate::error::Span::new(&self.path, line, col))); }
            let mut r: i64 = 1;
            let mut bb = bp;
            let mut e = ep as u64;
            while e > 0 { if e & 1 == 1 { r = r.wrapping_mul(bb); } bb = bb.wrapping_mul(bb); e >>= 1; }
            Ok(Value::I64(r))
        } else if callee == "to_string" {
            if args.len() != 1 { return Err(MoroError::runtime_at("to_string() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.peek_value(&args[0], env)?;
            match v {
                Value::I32(n) => Ok(Value::String(n.to_string())),
                Value::I64(n) => Ok(Value::String(n.to_string())),
                Value::Bool(b) => Ok(Value::String(b.to_string())),
                Value::String(s) => Ok(Value::String(s)),
                Value::F64(n) => Ok(Value::String(n.to_string())),
                other => Err(MoroError::runtime_at(format!("to_string() only supports i32/i64/f64/bool/string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "contains" {
            if args.len() != 2 { return Err(MoroError::runtime_at("contains() expects 2 args (s, sub)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let sub = self.peek_value(&args[1], env)?;
            match (s, sub) {
                (Value::String(s), Value::String(sub)) => Ok(Value::Bool(s.contains(&sub))),
                (a,b) => Err(MoroError::runtime_at(format!("contains() expects (string,string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "starts_with" {
            if args.len() != 2 { return Err(MoroError::runtime_at("starts_with() expects 2 args (s, prefix)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let p = self.peek_value(&args[1], env)?;
            match (s, p) {
                (Value::String(s), Value::String(p)) => Ok(Value::Bool(s.starts_with(&p))),
                (a,b) => Err(MoroError::runtime_at(format!("starts_with() expects (string,string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "ends_with" {
            if args.len() != 2 { return Err(MoroError::runtime_at("ends_with() expects 2 args (s, suffix)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let p = self.peek_value(&args[1], env)?;
            match (s, p) {
                (Value::String(s), Value::String(p)) => Ok(Value::Bool(s.ends_with(&p))),
                (a,b) => Err(MoroError::runtime_at(format!("ends_with() expects (string,string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "trim" {
            if args.len() != 1 { return Err(MoroError::runtime_at("trim() expects 1 arg (s)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            match s {
                Value::String(s) => Ok(Value::String(s.trim().to_string())),
                other => Err(MoroError::runtime_at(format!("trim() expects string, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "to_upper" || callee == "to_lower" {
            if args.len() != 1 { return Err(MoroError::runtime_at(format!("{}() expects 1 arg (s)", callee), crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            match s {
                Value::String(s) => Ok(Value::String(if callee == "to_upper" { s.to_uppercase() } else { s.to_lowercase() })),
                other => Err(MoroError::runtime_at(format!("{}() expects string, got {}", callee, other.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "repeat" {
            if args.len() != 2 { return Err(MoroError::runtime_at("repeat() expects 2 args (s, n)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let n = self.peek_value(&args[1], env)?;
            let n = match n { Value::I32(v) => Value::I64(v as i64), other => other };
            match (s, n) {
                (Value::String(s), Value::I64(n)) => {
                    if n < 0 { return Err(MoroError::runtime_at("repeat() count must be non-negative", crate::error::Span::new(&self.path, line, col))); }
                    Ok(Value::String(s.repeat(n as usize)))
                }
                (a, b) => Err(MoroError::runtime_at(format!("repeat() expects (string,int), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "replace" {
            if args.len() != 3 { return Err(MoroError::runtime_at("replace() expects 3 args (s, from, to)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let from = self.peek_value(&args[1], env)?;
            let to = self.peek_value(&args[2], env)?;
            match (s, from, to) {
                (Value::String(s), Value::String(from), Value::String(to)) => Ok(Value::String(s.replace(&from, &to))),
                (a,b,c) => Err(MoroError::runtime_at(format!("replace() expects (string,string,string), got ({},{},{})", a.type_name(), b.type_name(), c.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "split" {
            if args.len() != 2 { return Err(MoroError::runtime_at("split() expects 2 args (s, sep)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let sep = self.peek_value(&args[1], env)?;
            match (s, sep) {
                (Value::String(s), Value::String(sep)) => Ok(Value::Array(s.split(&sep).map(|p| Value::String(p.to_string())).collect())),
                (a,b) => Err(MoroError::runtime_at(format!("split() expects (string,string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "join" {
            if args.len() != 2 { return Err(MoroError::runtime_at("join() expects 2 args (arr, sep)", crate::error::Span::new(&self.path, line, col))); }
            let arr = self.peek_value(&args[0], env)?;
            let sep = self.peek_value(&args[1], env)?;
            match (arr, sep) {
                (Value::Array(items), Value::String(sep)) => {
                    let mut out: Vec<String> = Vec::new();
                    for it in items {
                        match it { Value::String(s) => out.push(s), other => return Err(MoroError::runtime_at(format!("join() expects [string], got element {}", other.type_name()), crate::error::Span::new(&self.path, line, col))) }
                    }
                    Ok(Value::String(out.join(&sep)))
                }
                (a,b) => Err(MoroError::runtime_at(format!("join() expects ([string],string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "char_at" {
            if args.len() != 2 { return Err(MoroError::runtime_at("char_at() expects 2 args (s, index)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let i = self.eval_expr(&args[1], env)?;
            let i = match i {
                Value::I64(v) => v,
                Value::I32(v) => v as i64,
                other => return Err(MoroError::runtime_at(format!("char_at() expects integer index, got {}", other.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
            match s {
                Value::String(s) => {
                    if i < 0 { return Ok(Value::OptionVal(None)); }
                    let ch = s.chars().nth(i as usize);
                    Ok(Value::OptionVal(ch.map(|c| Box::new(Value::String(c.to_string())))))
                }
                a => Err(MoroError::runtime_at(format!("char_at() expects string, got {}", a.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "substring" {
            if args.len() != 3 { return Err(MoroError::runtime_at("substring() expects 3 args (s, start, len)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let start = self.eval_expr(&args[1], env)?;
            let len = self.eval_expr(&args[2], env)?;
            let (start, len) = match (start, len) {
                (Value::I64(a), Value::I64(b)) => (a,b),
                (Value::I32(a), Value::I64(b)) => (a as i64,b),
                (Value::I64(a), Value::I32(b)) => (a,b as i64),
                (Value::I32(a), Value::I32(b)) => (a as i64,b as i64),
                (a,b) => return Err(MoroError::runtime_at(format!("substring() expects integer start/len, got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            };
            match s {
                Value::String(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    if start < 0 || len < 0 || (start as usize) + (len as usize) > chars.len() {
                        return Err(MoroError::runtime_at(format!("substring() out of bounds: start={}, len={}, char_len={}", start, len, chars.len()), crate::error::Span::new(&self.path, line, col)));
                    }
                    let out: String = chars[(start as usize)..((start as usize)+(len as usize))].iter().collect();
                    Ok(Value::String(out))
                }
                a => Err(MoroError::runtime_at(format!("substring() expects string, got {}", a.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "index_of" {
            if args.len() != 2 { return Err(MoroError::runtime_at("index_of() expects 2 args (s, needle)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            let needle = self.peek_value(&args[1], env)?;
            match (s, needle) {
                (Value::String(s), Value::String(needle)) => {
                    if needle.is_empty() { return Ok(Value::I64(0)); }
                    let chars: Vec<char> = s.chars().collect();
                    let needle_chars: Vec<char> = needle.chars().collect();
                    if needle_chars.is_empty() { return Ok(Value::I64(0)); }
                    let mut found: i64 = -1;
                    if needle_chars.len() <= chars.len() {
                        for i in 0..=(chars.len() - needle_chars.len()) {
                            if chars[i..i+needle_chars.len()] == needle_chars[..] { found = i as i64; break; }
                        }
                    }
                    Ok(Value::I64(found))
                }
                (a,b) => Err(MoroError::runtime_at(format!("index_of() expects (string,string), got ({},{})", a.type_name(), b.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "parse_int" {
            if args.len() != 1 { return Err(MoroError::runtime_at("parse_int() expects 1 arg (s)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            match s {
                Value::String(s) => {
                    match s.trim().parse::<i64>() {
                        Ok(v) => Ok(Value::ResultVal(Ok(Box::new(Value::I64(v))))),
                        Err(_) => Ok(Value::ResultVal(Err(Box::new(Value::String("invalid integer".to_string()))))),
                    }
                }
                a => Err(MoroError::runtime_at(format!("parse_int() expects string, got {}", a.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "parse_float" {
            if args.len() != 1 { return Err(MoroError::runtime_at("parse_float() expects 1 arg (s)", crate::error::Span::new(&self.path, line, col))); }
            let s = self.peek_value(&args[0], env)?;
            match s {
                Value::String(s) => {
                    match s.trim().parse::<f64>() {
                        Ok(v) => Ok(Value::ResultVal(Ok(Box::new(Value::F64(v))))),
                        Err(_) => Ok(Value::ResultVal(Err(Box::new(Value::String("invalid float".to_string()))))),
                    }
                }
                a => Err(MoroError::runtime_at(format!("parse_float() expects string, got {}", a.type_name()), crate::error::Span::new(&self.path, line, col))),
            }
        } else if callee == "Some" {
            if args.len() != 1 { return Err(MoroError::runtime_at("Some() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            Ok(Value::OptionVal(Some(Box::new(v))))
        } else if callee == "None" {
            Ok(Value::OptionVal(None))
        } else if callee == "Ok" {
            if args.len() != 1 { return Err(MoroError::runtime_at("Ok() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            Ok(Value::ResultVal(Ok(Box::new(v))))
        } else if callee == "Err" {
            if args.len() != 1 { return Err(MoroError::runtime_at("Err() expects 1 arg", crate::error::Span::new(&self.path, line, col))); }
            let v = self.eval_expr(&args[0], env)?;
            Ok(Value::ResultVal(Err(Box::new(v))))
        } else {
            Err(MoroError::runtime_at(format!("unknown function '{}'", callee), crate::error::Span::new(&self.path, line, col)))
        }
    }

    #[inline(never)]
    fn eval_method_call(&mut self, target: &Expr, method: &str, args: &[Expr], env: &mut Env, line: usize, col: usize) -> Result<Value, MoroError> {
        if let Expr::Ident(name, _, _) = target {
            // module function call
            let qf = format!("{}::{}", name, method);
            let resolved_qf = self.resolve_qualified(&qf);
            if self.functions.contains_key(&resolved_qf) {
                let mut vals = Vec::new();
                for a in args { vals.push(self.eval_call_arg(a, env)?); }
                return self.call_function(&resolved_qf, vals, Some(crate::error::Span::new(&self.path, line, col)));
            }
            // static method on type
            if let Some(func) = self.methods.get(name.as_str()).and_then(|m| m.get(method)).cloned() {
                let has_self = func.params.first().map(|p| p.name == "self").unwrap_or(false);
                let mut vals = Vec::new();
                if has_self {
                    // calling static-style on type but method expects self - error
                    return Err(MoroError::runtime_at(format!("method '{}.{}' requires self", name, method), crate::error::Span::new(&self.path, line, col)));
                }
                for a in args { vals.push(self.eval_call_arg(a, env)?); }
                return self.call_method_def(name, method, &func, vals, Some(crate::error::Span::new(&self.path, line, col)));
            }
        }
        // Plain `self` methods only borrow the receiver: peek (clone)
        // lvalue targets instead of moving them. `mut self` and
        // temporary targets are evaluated (moved) as before.
        let is_lvalue = matches!(target, Expr::Ident(..) | Expr::SelfVal(..) | Expr::Field { .. } | Expr::Index { .. });
        let place_method = matches!(method, "push" | "pop" | "reverse") && is_lvalue;
        let mut place: Option<(String, Vec<PlaceStep>)> = None;
        let (target_val, owned) = if place_method {
            let (root, steps, recv) = self.place_receiver(target, env, line, col)?;
            if matches!(recv, Value::Array(_)) { place = Some((root, steps)); }
            (recv, false)
        } else if is_lvalue {
            (self.peek_value(target, env)?, false)
        } else {
            (self.eval_expr(target, env)?, true)
        };
        if matches!(target_val, Value::String(_) | Value::Array(_) | Value::Map(_)) {
            return self.eval_dot_method(target, target_val, method, args, env, crate::error::Span::new(&self.path, line, col), place);
        }
        let sname = match &target_val { Value::Struct { name, .. } | Value::Enum { name, .. } => name.clone(), other => return Err(MoroError::runtime_at(format!("cannot call method '{}' on {}: expected a struct value", method, other.type_name()), crate::error::Span::new(&self.path, line, col))) };
        let func = match self.methods.get(&sname).and_then(|m| m.get(method)).cloned() {
            Some(f) => f,
            None => {
                if method == "clone" && args.is_empty() {
                    return Ok(deep_clone_value(&target_val));
                }
                let mut avail: Vec<&String> = self.methods.get(&sname).map(|m| m.keys().collect()).unwrap_or_default();
                avail.sort();
                let hint = if avail.is_empty() { String::new() } else { format!(" (available methods: {})", avail.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) };
                return Err(MoroError::runtime_at(format!("unknown method '{}.{}'{}", sname, method, hint), crate::error::Span::new(&self.path, line, col)));
            }
        };
        let has_self = func.params.first().map(|p| p.name == "self").unwrap_or(false);
        let self_mutable = func.params.first().map(|p| p.name == "self" && p.mutable).unwrap_or(false);
        let mut vals = Vec::new();
        if has_self {
            if !owned && self_mutable {
                // Consume the receiver like a normal move.
                vals.push(self.eval_expr(target, env)?);
            } else {
                vals.push(target_val);
            }
        }
        for a in args { vals.push(self.eval_call_arg(a, env)?); }
        self.call_method_def(&sname, method, &func, vals, Some(crate::error::Span::new(&self.path, line, col)))
    }

}

fn coerce_to_type(v: Value, ty: &TypeName, span: Option<&crate::error::Span>) -> Result<Value, MoroError> {
    let err = |msg: String| match span { Some(s) => MoroError::runtime_at(msg, s.clone()), None => MoroError::runtime(msg) };
    match (ty, v) {
        (TypeName::I32, Value::I64(n)) => Ok(match i32::try_from(n) { Ok(v) => Value::I32(v), Err(_) => Value::I64(n) }),
        (TypeName::I32, Value::I32(n)) => Ok(Value::I32(n)),
        (TypeName::I64, Value::I64(n)) => Ok(Value::I64(n)),
        (TypeName::I64, Value::I32(n)) => Ok(Value::I64(n as i64)),
        (TypeName::F64, Value::F64(n)) => Ok(Value::F64(n)),
        (TypeName::F64, Value::I32(n)) => Ok(Value::F64(n as f64)),
        (TypeName::F64, Value::I64(n)) => Ok(Value::F64(n as f64)),
        (TypeName::Bool, Value::Bool(b)) => Ok(Value::Bool(b)),
        (TypeName::String, Value::String(s)) => Ok(Value::String(s)),
        (TypeName::Array(inner), Value::Array(items)) => {
            let mut out = Vec::new();
            for it in items { out.push(coerce_to_type(it, inner, span)?); }
            Ok(Value::Array(out))
        }
        (TypeName::Option(inner), Value::OptionVal(Some(v))) => Ok(Value::OptionVal(Some(Box::new(coerce_to_type(*v, inner, span)?)))),
        (TypeName::Option(_), Value::OptionVal(None)) => Ok(Value::OptionVal(None)),
        (TypeName::Result(ok_t, _), Value::ResultVal(Ok(v))) => Ok(Value::ResultVal(Ok(Box::new(coerce_to_type(*v, ok_t, span)?)))),
        (TypeName::Result(_, err_t), Value::ResultVal(Err(v))) => Ok(Value::ResultVal(Err(Box::new(coerce_to_type(*v, err_t, span)?)))),
        (TypeName::Map(kt, vt), Value::Map(m)) => {
            {
                let mut entries = lock_map_mut(&m);
                for (k2, v2) in entries.iter_mut() {
                    *k2 = coerce_to_type(std::mem::replace(k2, Value::Unit), kt, span)?;
                    *v2 = coerce_to_type(std::mem::replace(v2, Value::Unit), vt, span)?;
                }
            }
            Ok(Value::Map(m))
        }
        (TypeName::Named(name, _), Value::Struct { name: sname, fields }) => {
            // Mismatch passes through: a bare Named type may be a generic
            // type parameter (e.g. `T`) instantiated with a struct, which
            // is indistinguishable here from a wrong struct name; the
            // typechecker has already validated the program statically.
            let _ = (&name, &sname);
            Ok(Value::Struct { name: sname, fields })
        }
        (TypeName::Qualified { module, name, .. }, Value::Struct { name: sname, fields }) => {
            let q = format!("{}::{}", module, name);
            if q == sname || name == &sname { Ok(Value::Struct { name: sname, fields }) }
            else { Err(err(format!("type mismatch: expected {}, got {}", q, sname))) }
        }
        (TypeName::Named(name, _), Value::Enum { name: ename, variant, fields }) => {
            let _ = (&name, &ename);
            Ok(Value::Enum { name: ename, variant, fields })
        }
        (TypeName::Qualified { module, name, .. }, Value::Enum { name: ename, variant, fields }) => {
            let q = format!("{}::{}", module, name);
            if q == ename || name == &ename { Ok(Value::Enum { name: ename, variant, fields }) }
            else { Err(err(format!("type mismatch: expected {}, got {}", q, ename))) }
        }
        (TypeName::SelfType, Value::Struct { name: sname, fields }) => Ok(Value::Struct { name: sname, fields }),
        (TypeName::SelfType, Value::Enum { name: ename, variant, fields }) => Ok(Value::Enum { name: ename, variant, fields }),
        (TypeName::Unit, Value::Unit) => Ok(Value::Unit),
        (TypeName::Fn(_, _), fnval @ Value::Fn { .. }) => Ok(fnval),
        (TypeName::Named(_, _), v) => Ok(v),
        (TypeName::Qualified { .. }, v) => Ok(v),
        (ty, v) => Err(err(format!("type mismatch: expected {}, got {}", type_name_of(ty), v.type_name()))),
    }
}


fn type_name_of(t: &TypeName) -> String {
    match t {
        TypeName::I32 => "i32".into(),
        TypeName::I64 => "i64".into(),
        TypeName::F64 => "f64".into(),
        TypeName::Bool => "bool".into(),
        TypeName::String => "string".into(),
        TypeName::Unit => "()".into(),
        TypeName::SelfType => "Self".into(),
        TypeName::Array(inner) => format!("[{}]", type_name_of(inner)),
        TypeName::Option(inner) => format!("Option[{}]", type_name_of(inner)),
        TypeName::Result(ok, err) => format!("Result[{}, {}]", type_name_of(ok), type_name_of(err)),
        TypeName::Map(k, v) => format!("Map[{}, {}]", type_name_of(k), type_name_of(v)),
        TypeName::Fn(args, ret) => format!("fn({}) -> {}", args.iter().map(type_name_of).collect::<Vec<_>>().join(", "), type_name_of(ret)),
        TypeName::Named(name, _) => name.clone(),
        TypeName::Qualified { module, name, .. } => format!("{}::{}", module, name),
    }
}

fn lock_map(m: &Arc<Mutex<Vec<(Value, Value)>>>) -> std::sync::MutexGuard<'_, Vec<(Value, Value)>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_map_mut(m: &Arc<Mutex<Vec<(Value, Value)>>>) -> std::sync::MutexGuard<'_, Vec<(Value, Value)>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn deep_clone_value(v: &Value) -> Value {
    match v {
        Value::Map(m) => Value::Map(Arc::new(Mutex::new(lock_map(m).iter().map(|(k, val)| (deep_clone_value(k), deep_clone_value(val))).collect()))),
        Value::Array(items) => Value::Array(items.iter().map(deep_clone_value).collect()),
        Value::Struct { name, fields } => Value::Struct { name: name.clone(), fields: fields.iter().map(|(k, val)| (k.clone(), deep_clone_value(val))).collect() },
        Value::Enum { name, variant, fields } => Value::Enum { name: name.clone(), variant: variant.clone(), fields: fields.iter().map(deep_clone_value).collect() },
        Value::OptionVal(o) => Value::OptionVal(o.as_ref().map(|x| Box::new(deep_clone_value(x)))),
        Value::ResultVal(r) => match r {
            Ok(x) => Value::ResultVal(Ok(Box::new(deep_clone_value(x)))),
            Err(x) => Value::ResultVal(Err(Box::new(deep_clone_value(x)))),
        },
        Value::Fn { func, captures, origin } => Value::Fn { func: func.clone(), captures: captures.iter().map(|(n, val, m)| (n.clone(), deep_clone_value(val), *m)).collect(), origin: origin.clone() },
        other => other.clone(),
    }
}

fn map_key_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) => x == y,
        _ => match (as_i64(a), as_i64(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::I64(n) => Some(*n),
        Value::I32(n) => Some(*n as i64),
        _ => None,
    }
}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::F64(n) => Some(*n),
        Value::I64(n) => Some(*n as f64),
        Value::I32(n) => Some(*n as f64),
        _ => None,
    }
}

fn eval_binary(op: BinaryOp, l: Value, r: Value, path: &str, line: usize, col: usize) -> Result<Value, MoroError> {
    let span = crate::error::Span::new(path, line, col);
    match op {
        BinaryOp::Add => {
            match (&l, &r) {
                (Value::I32(a), Value::I32(b)) => return Ok(Value::I64((*a as i64).wrapping_add(*b as i64))),
                (Value::I64(a), Value::I64(b)) => return Ok(Value::I64(a.wrapping_add(*b))),
                _ => {}
            }
            if let (Some(a), Some(b)) = (as_f64(&l), as_f64(&r))
                && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) { return Ok(Value::F64(a + b)); }
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a.wrapping_add(b))); }
            match (l, r) {
                (Value::String(a), Value::String(b)) => Ok(Value::String(a + &b)),
                (a, b) => Err(MoroError::runtime_at(format!("invalid + for {} and {}", a.type_name(), b.type_name()), span)),
            }
        }
        BinaryOp::Sub => {
            match (&l, &r) {
                (Value::I32(a), Value::I32(b)) => return Ok(Value::I64((*a as i64).wrapping_sub(*b as i64))),
                (Value::I64(a), Value::I64(b)) => return Ok(Value::I64(a.wrapping_sub(*b))),
                _ => {}
            }
            if let (Some(a), Some(b)) = (as_f64(&l), as_f64(&r))
                && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) { return Ok(Value::F64(a - b)); }
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a.wrapping_sub(b))); }
            Err(MoroError::runtime_at(format!("invalid - for {} and {}", l.type_name(), r.type_name()), span))
        }
        BinaryOp::Mul => {
            match (&l, &r) {
                (Value::String(s), Value::I32(n)) => { if *n < 0 { return Err(MoroError::runtime_at("string * count must be non-negative", span)); } return Ok(Value::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                (Value::String(s), Value::I64(n)) => { if *n < 0 { return Err(MoroError::runtime_at("string * count must be non-negative", span)); } return Ok(Value::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                (Value::I32(n), Value::String(s)) => { if *n < 0 { return Err(MoroError::runtime_at("string * count must be non-negative", span)); } return Ok(Value::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                (Value::I64(n), Value::String(s)) => { if *n < 0 { return Err(MoroError::runtime_at("string * count must be non-negative", span)); } return Ok(Value::String(if *n <= 0 { String::new() } else { s.repeat(*n as usize) })); }
                (Value::I32(a), Value::I32(b)) => return Ok(Value::I64((*a as i64).wrapping_mul(*b as i64))),
                (Value::I64(a), Value::I64(b)) => return Ok(Value::I64(a.wrapping_mul(*b))),
                _ => {}
            }
            if let (Some(a), Some(b)) = (as_f64(&l), as_f64(&r))
                && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) { return Ok(Value::F64(a * b)); }
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) { return Ok(Value::I64(a.wrapping_mul(b))); }
            Err(MoroError::runtime_at(format!("invalid * for {} and {}", l.type_name(), r.type_name()), span))
        }
        BinaryOp::Div => {
            match (&l, &r) {
                (Value::I32(a), Value::I32(b)) => {
                    if *b == 0 { return Err(MoroError::runtime_at("division by zero", span)); }
                    return Ok(Value::I64((*a as i64).wrapping_div(*b as i64)));
                }
                (Value::I64(a), Value::I64(b)) => {
                    if *b == 0 { return Err(MoroError::runtime_at("division by zero", span)); }
                    return Ok(Value::I64(a.wrapping_div(*b)));
                }
                _ => {}
            }
            if let (Some(a), Some(b)) = (as_f64(&l), as_f64(&r))
                && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) {
                    if b == 0.0 { return Err(MoroError::runtime_at("division by zero", span)); }
                    return Ok(Value::F64(a / b));
                }
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) {
                if b == 0 { return Err(MoroError::runtime_at("division by zero", span)); }
                return Ok(Value::I64(a.wrapping_div(b)));
            }
            Err(MoroError::runtime_at(format!("invalid / for {} and {}", l.type_name(), r.type_name()), span))
        }
        BinaryOp::Mod => {
            match (&l, &r) {
                (Value::I32(a), Value::I32(b)) => {
                    if *b == 0 { return Err(MoroError::runtime_at("modulo by zero", span)); }
                    return Ok(Value::I64((*a as i64).wrapping_rem(*b as i64)));
                }
                (Value::I64(a), Value::I64(b)) => {
                    if *b == 0 { return Err(MoroError::runtime_at("modulo by zero", span)); }
                    return Ok(Value::I64(a.wrapping_rem(*b)));
                }
                _ => {}
            }
            if let (Some(a), Some(b)) = (as_f64(&l), as_f64(&r))
                && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) {
                    if b == 0.0 { return Err(MoroError::runtime_at("modulo by zero", span)); }
                    return Ok(Value::F64(a % b));
                }
            if let (Some(a), Some(b)) = (as_i64(&l), as_i64(&r)) {
                if b == 0 { return Err(MoroError::runtime_at("modulo by zero", span)); }
                return Ok(Value::I64(a.wrapping_rem(b)));
            }
            Err(MoroError::runtime_at(format!("invalid % for {} and {}", l.type_name(), r.type_name()), span))
        }
        BinaryOp::Eq => Ok(Value::Bool(eq_val(&l, &r, &span)?)),
        BinaryOp::NotEq => Ok(Value::Bool(!eq_val(&l, &r, &span)?)),
        BinaryOp::Lt => cmp_val(&l, &r, |o| o.is_lt(), &span),
        BinaryOp::LtEq => cmp_val(&l, &r, |o| o.is_le(), &span),
        BinaryOp::Gt => cmp_val(&l, &r, |o| o.is_gt(), &span),
        BinaryOp::GtEq => cmp_val(&l, &r, |o| o.is_ge(), &span),
        BinaryOp::And | BinaryOp::Or => {
            match (l, r) {
                (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(if matches!(op, BinaryOp::And) { a && b } else { a || b })),
                (a,b) => Err(MoroError::runtime_at(format!("logical operator requires bool, got {} and {}", a.type_name(), b.type_name()), span)),
            }
        }
    }
}

fn eq_val(l: &Value, r: &Value, span: &crate::error::Span) -> Result<bool, MoroError> {
    if let (Some(a), Some(b)) = (as_i64(l), as_i64(r)) { return Ok(a == b); }
    if let (Some(a), Some(b)) = (as_f64(l), as_f64(r))
        && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) { return Ok(a == b); }
    match (l, r) {
        (Value::Bool(a), Value::Bool(b)) => Ok(a == b),
        (Value::String(a), Value::String(b)) => Ok(a == b),
        (Value::Unit, Value::Unit) => Ok(true),
        (Value::OptionVal(a), Value::OptionVal(b)) => match (a, b) {
            (None, None) => Ok(true),
            (Some(a), Some(b)) => eq_val(a, b, span),
            _ => Ok(false),
        },
        (Value::ResultVal(a), Value::ResultVal(b)) => match (a, b) {
            (Ok(a), Ok(b)) => eq_val(a, b, span),
            (Err(a), Err(b)) => eq_val(a, b, span),
            _ => Ok(false),
        },
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() { return Ok(false); }
            for (x, y) in a.iter().zip(b.iter()) { if !eq_val(x, y, span)? { return Ok(false); } }
            Ok(true)
        }
        (Value::Map(a), Value::Map(b)) => {
            if Arc::ptr_eq(a, b) { return Ok(true); }
            let ea = lock_map(a);
            let eb = lock_map(b);
            if ea.len() != eb.len() { return Ok(false); }
            for ((ka, va), (kb, vb)) in ea.iter().zip(eb.iter()) {
                if !eq_val(ka, kb, span)? || !eq_val(va, vb, span)? { return Ok(false); }
            }
            Ok(true)
        }
        (Value::Struct { name: na, fields: fa }, Value::Struct { name: nb, fields: fb }) => {
            if !name_suffix_eq(na, nb) || fa.len() != fb.len() { return Ok(false); }
            for ((ka, va), (kb, vb)) in fa.iter().zip(fb.iter()) {
                if ka != kb || !eq_val(va, vb, span)? { return Ok(false); }
            }
            Ok(true)
        }
        (Value::Enum { name: na, variant: va, fields: fa }, Value::Enum { name: nb, variant: vb, fields: fb }) => {
            if !name_suffix_eq(na, nb) || va != vb || fa.len() != fb.len() { return Ok(false); }
            for (x, y) in fa.iter().zip(fb.iter()) {
                if !eq_val(x, y, span)? { return Ok(false); }
            }
            Ok(true)
        }
        (Value::Fn { func: fa, captures: ca, origin: oa }, Value::Fn { func: fb, captures: cb, origin: ob }) => {
            if !(oa == ob && (Arc::ptr_eq(fa, fb) || (fa.name == fb.name && fa.line == fb.line && fa.col == fb.col))) || ca.len() != cb.len() {
                return Ok(false);
            }
            for ((na, va, _), (nb, vb, _)) in ca.iter().zip(cb.iter()) {
                if na != nb || !eq_val(va, vb, span)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (a, b) => Err(MoroError::runtime_at(format!("cannot compare {} and {}", a.type_name(), b.type_name()), span.clone())),
    }
}

fn cmp_val(l: &Value, r: &Value, f: impl Fn(std::cmp::Ordering) -> bool, span: &crate::error::Span) -> Result<Value, MoroError> {
    if let (Some(a), Some(b)) = (as_i64(l), as_i64(r)) { return Ok(Value::Bool(f(a.cmp(&b)))); }
    if let (Some(a), Some(b)) = (as_f64(l), as_f64(r))
        && (matches!(l, Value::F64(_)) || matches!(r, Value::F64(_))) {
            return Ok(Value::Bool(match a.partial_cmp(&b) { Some(o) => f(o), None => false }));
        }
    match (l, r) {
        (Value::String(a), Value::String(b)) => Ok(Value::Bool(f(a.cmp(b)))),
        (a, b) => Err(MoroError::runtime_at(format!("cannot order {} and {}", a.type_name(), b.type_name()), span.clone())),
    }
}
