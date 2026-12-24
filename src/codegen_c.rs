use std::collections::HashMap;
use crate::ast::*;
use crate::error::MoroError;

pub fn generate(program: &Program, path: &str, modules: &HashMap<String, Program>) -> Result<String, MoroError> {
    let mut g = Gen::new(path, modules);
    g.emit_runtime();
    g.collect(program)?;
    g.emit_all(program)?;
    Ok(g.out)
}

pub struct CStreaming<'a> {
    g: Gen<'a>,
    main_skeleton: &'a Program,
}

impl<'a> CStreaming<'a> {
    pub fn new(path: &str, modules_skeleton: &'a HashMap<String, Program>, main_skeleton: &'a Program) -> Self {
        let mut g = Gen::new(path, modules_skeleton);
        g.emit_runtime();
        Self { g, main_skeleton }
    }
    pub fn collect_skeletons(&mut self) -> Result<(), MoroError> {
        self.g.collect(self.main_skeleton)?;
        self.g.emit_forward_decls(self.main_skeleton)
    }
    pub fn main_fn(&mut self, f: &Function) -> Result<(), MoroError> {
        let n = self.g.mangle_fn(None, &f.name);
        self.g.emit_func(&n, f)
    }
    pub fn main_method(&mut self, f: &Function, self_type: &str) -> Result<(), MoroError> {
        let n = self.g.mangle_method(None, self_type, &f.name);
        self.g.emit_func(&n, f)
    }
    pub fn module_fn(&mut self, mpath: &str, f: &Function) -> Result<(), MoroError> {
        let primary = self.g.primary_for(mpath);
        let n = self.g.mangle_fn(Some(&primary), &f.name);
        self.g.cur_module = Some(primary);
        let r = self.g.emit_func(&n, f);
        self.g.cur_module = None;
        r
    }
    pub fn module_method(&mut self, mpath: &str, f: &Function, self_type: &str) -> Result<(), MoroError> {
        let primary = self.g.primary_for(mpath);
        let n = self.g.mangle_method(Some(&primary), self_type, &f.name);
        self.g.cur_module = Some(primary);
        let r = self.g.emit_func(&n, f);
        self.g.cur_module = None;
        r
    }
    pub fn finish(mut self) -> String {
        self.g.emit_thunks();
        self.g.flush_lambda_defs();
        self.g.emit_main_wrapper();
        self.g.out
    }
}

struct Gen<'a> {
    out: String,
    root_path: String,
    modules: &'a HashMap<String, Program>,
    tmp: usize,
    fn_names: HashMap<String, String>,
    method_names: HashMap<(String, String), String>,
    lambda_names: Vec<String>,
    lambda_defs: Vec<String>,
    lambda_done: std::collections::HashSet<String>,
    scopes: Vec<Vec<(String, String)>>,
    var_counter: usize,
    cur_module: Option<String>,
    sibling_fn_names: HashMap<(String, String), String>,
    caller_fn_names: HashMap<(String, String), String>,
    var_widths: HashMap<String, String>,
    cur_ret_width: Option<String>,
}

impl<'a> Gen<'a> {
    fn new(path: &str, modules: &'a HashMap<String, Program>) -> Self {
        Self { out: String::new(), root_path: path.to_string(), modules, tmp: 0, fn_names: HashMap::new(), method_names: HashMap::new(), lambda_names: Vec::new(), lambda_defs: Vec::new(), lambda_done: std::collections::HashSet::new(), scopes: Vec::new(), var_counter: 0, cur_module: None, sibling_fn_names: HashMap::new(), caller_fn_names: HashMap::new(), var_widths: HashMap::new(), cur_ret_width: None }
    }
    fn wl(&mut self, s: &str) { self.out.push_str(s); self.out.push('\n'); }
    fn tmp(&mut self) -> String { self.tmp += 1; format!("_t{}", self.tmp) }
    fn coerce_spec(ty: &TypeName) -> Option<String> {
        // Call template (with one "{}" hole) for the runtime helper that coerces
        // a value to the declared numeric types, recursively through arrays,
        // Options, both Result sides and Maps. Spec grammar: i=i32, l=i64,
        // f=f64, [_]=array, O=option, R<ok>,<err>=result, M<k>,<v>=map,
        // _=pass-through subtree.
        fn spec(ty: &TypeName) -> Option<String> {
            match ty {
                TypeName::I32 => Some("i".into()),
                TypeName::I64 => Some("l".into()),
                TypeName::F64 => Some("f".into()),
                TypeName::Array(inner) => spec(inner).map(|x| format!("[{x}]")),
                TypeName::Option(inner) => spec(inner).map(|x| format!("O{x}")),
                TypeName::Result(a, b) => {
                    let sa = spec(a).unwrap_or_else(|| "_".into());
                    let sb = spec(b).unwrap_or_else(|| "_".into());
                    if sa == "_" && sb == "_" { None } else { Some(format!("R{sa},{sb}")) }
                }
                TypeName::Map(k, v) => {
                    let sk = spec(k).unwrap_or_else(|| "_".into());
                    let sv = spec(v).unwrap_or_else(|| "_".into());
                    if sk == "_" && sv == "_" { None } else { Some(format!("M{sk},{sv}")) }
                }
                _ => None,
            }
        }
        spec(ty).map(|x| format!("mv_coerce_spec({{}} , \"{x}\")"))
    }
    fn spec_has_f64(ty: &TypeName) -> bool {
        match ty {
            TypeName::F64 => true,
            TypeName::Array(inner) | TypeName::Option(inner) => Self::spec_has_f64(inner),
            TypeName::Result(a, b) | TypeName::Map(a, b) => Self::spec_has_f64(a) || Self::spec_has_f64(b),
            _ => false,
        }
    }
    fn coerce_width(v: String, width: Option<&str>) -> String {
        match width {
            Some(t) => t.replacen("{}", &v, 1),
            None => v,
        }
    }
    fn lit_i64(e: &Expr, emitted: String) -> String {
        // integer literals default to i64 (matches interpreter); typed bindings retag
        match e {
            Expr::Int(..) => format!("mv_to_i64({emitted})"),
            Expr::Unary { op: UnaryOp::Neg, expr, .. } if matches!(**expr, Expr::Int(..)) => format!("mv_to_i64({emitted})"),
            _ => emitted,
        }
    }
    fn emit_runtime(&mut self) { let esc = self.root_path.replace('\\', "\\\\").replace('"', "\\\""); self.wl(&format!("#define MORO_SRC_FILE \"{}\"", esc)); self.wl(RUNTIME); }

    fn push_scope(&mut self) { self.scopes.push(Vec::new()); }
    fn pop_scope(&mut self) { self.scopes.pop(); }
    fn fresh_cvar(&mut self, name: &str) -> String {
        self.var_counter += 1;
        format!("m_{}_{}", sanitize(name), self.var_counter)
    }
    fn define_var(&mut self, name: &str) -> String {
        let cn = self.fresh_cvar(name);
        if let Some(sc) = self.scopes.last_mut() {
            sc.push((name.to_string(), cn.clone()));
        } else {
            self.scopes.push(vec![(name.to_string(), cn.clone())]);
        }
        cn
    }
    fn resolve_var(&self, name: &str) -> Option<String> {
        for scope in self.scopes.iter().rev() {
            for (n, c) in scope.iter().rev() {
                if n == name { return Some(c.clone()); }
            }
        }
        None
    }
    fn vref(&self, name: &str) -> String {
        self.resolve_var(name).unwrap_or_else(|| cvar(name))
    }
    fn visible_vars(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for scope in &self.scopes {
            for (n, _) in scope {
                if !out.contains(n) { out.push(n.clone()); }
            }
        }
        out
    }
    fn pattern_names(pat: &Pattern) -> Vec<String> {
        fn collect(pat: &Pattern, out: &mut Vec<String>) {
            match pat {
                Pattern::Bind(n, _, _) | Pattern::Some(n, _, _) | Pattern::Ok(n, _, _) | Pattern::Err(n, _, _) => out.push(n.clone()),
                Pattern::Enum { fields, .. } => { for f in fields { collect(f, out); } }
                Pattern::Struct { fields, .. } => { for (_, f) in fields { collect(f, out); } }
                _ => {}
            }
        }
        let mut v = Vec::new();
        collect(pat, &mut v);
        v
    }
    fn emit_thunks(&mut self) {
        let mut thunks: Vec<String> = self.fn_names.values().cloned().collect();
        thunks.extend(self.sibling_fn_names.values().cloned());
        thunks.sort();
        thunks.dedup();
        for c in &thunks {
            self.wl(&format!("static MoroVal moro_thunk_{}(MoroVal* caps, size_t ncaps, MoroVal* args, size_t nargs) {{ (void)caps; (void)ncaps; return {}((int)nargs, args); }}", c, c));
        }
    }
    fn flush_lambda_defs(&mut self) {
        for d in std::mem::take(&mut self.lambda_defs) {
            self.wl(d.trim_end());
        }
    }
    fn emit_lambda_def(&mut self, lname: &str, caps: &[String], params: &[Param], ret_ty: Option<&TypeName>, body: &[Stmt]) -> Result<(), MoroError> {
        if self.lambda_done.contains(lname) { return Ok(()); }
        self.lambda_done.insert(lname.to_string());
        self.wl(&format!("MoroVal {}(MoroVal* caps, size_t ncaps, MoroVal* args, size_t nargs);", lname));
        let saved_out = std::mem::take(&mut self.out);
        let saved_scopes = std::mem::take(&mut self.scopes);
        let mut scope: Vec<(String, String)> = Vec::new();
        let mut param_cnames: Vec<String> = Vec::new();
        for p in params {
            if scope.iter().any(|(n, _)| n == &p.name) { param_cnames.push(String::new()); }
            else {
                let cn = self.fresh_cvar(&p.name);
                scope.push((p.name.clone(), cn.clone()));
                param_cnames.push(cn);
            }
        }
        let mut cap_cnames: Vec<String> = Vec::new();
        for c in caps {
            if scope.iter().any(|(n, _)| n == c) { cap_cnames.push(String::new()); }
            else {
                let cn = self.fresh_cvar(c);
                scope.push((c.clone(), cn.clone()));
                cap_cnames.push(cn);
            }
        }
        self.scopes = vec![scope];
        self.wl(&format!("MoroVal {}(MoroVal* caps, size_t ncaps, MoroVal* args, size_t nargs) {{", lname));
        self.wl("    (void)ncaps;");
        for (i, cn) in param_cnames.iter().enumerate() {
            if cn.is_empty() { continue; }
            let width = params.get(i).map(|p| Self::coerce_spec(&p.ty)).unwrap_or(None);
            if let Some(w) = &width && !params.get(i).map(|p| Self::spec_has_f64(&p.ty)).unwrap_or(false) { self.var_widths.insert(cn.clone(), w.clone()); }
            let init = Self::coerce_width(format!("mv_inc(args[{i}])"), width.as_deref());
            self.wl(&format!("    MoroVal {} __attribute__((cleanup(mv_dec))) = {};", cn, init));
        }
        for (i, cn) in cap_cnames.iter().enumerate() {
            if cn.is_empty() { continue; }
            self.wl(&format!("    MoroVal {} __attribute__((cleanup(mv_dec))) = mv_clone(caps[{}]);", cn, i));
        }
        let blk = Block { stmts: body.to_vec() };
        let saved_ret_width = std::mem::replace(&mut self.cur_ret_width, ret_ty.and_then(Self::coerce_spec));
        let mut ret = false;
        self.emit_block(&blk, 1, &mut ret)?;
        self.cur_ret_width = saved_ret_width;
        if !ret { self.wl("    return mv_unit();"); }
        self.wl("}");
        let text = std::mem::take(&mut self.out);
        self.out = saved_out;
        self.scopes = saved_scopes;
        self.lambda_defs.push(text);
        Ok(())
    }
    fn collect_lambdas_in_program(&mut self, prog: &Program) {
        for f in &prog.functions {
            for st in &f.body.stmts { self.walk_stmt_lambdas(st); }
        }
        for sd in &prog.structs {
            for m in &sd.methods {
                for st in &m.body.stmts { self.walk_stmt_lambdas(st); }
            }
        }
        for im in &prog.impls {
            for m in &im.methods {
                for st in &m.body.stmts { self.walk_stmt_lambdas(st); }
            }
        }
    }
    fn walk_block_lambdas(&mut self, b: &Block) {
        for st in &b.stmts { self.walk_stmt_lambdas(st); }
    }
    fn walk_stmt_lambdas(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { value, .. } => self.walk_expr_lambdas(value),
            Stmt::Assign { value, .. } => self.walk_expr_lambdas(value),
            Stmt::Return { value: Some(e), .. } => { self.walk_expr_lambdas(e); }
            Stmt::Expr(e) => self.walk_expr_lambdas(e),
            Stmt::If { cond, then_block, else_block, .. } => {
                self.walk_expr_lambdas(cond);
                self.walk_block_lambdas(then_block);
                if let Some(b) = else_block { self.walk_block_lambdas(b); }
            }
            Stmt::While { cond, body, .. } => { self.walk_expr_lambdas(cond); self.walk_block_lambdas(body); }
            Stmt::For { iter, body, .. } => { self.walk_expr_lambdas(iter); self.walk_block_lambdas(body); }
            Stmt::ForRange { start, end, body, .. } => { self.walk_expr_lambdas(start); self.walk_expr_lambdas(end); self.walk_block_lambdas(body); }
            Stmt::Block { block, .. } => { self.walk_block_lambdas(block); }
            Stmt::IndexAssign { target, index, value, .. } => { self.walk_expr_lambdas(target); self.walk_expr_lambdas(index); self.walk_expr_lambdas(value); }
            Stmt::FieldAssign { target, value, .. } => { self.walk_expr_lambdas(target); self.walk_expr_lambdas(value); }
            Stmt::Match { expr, arms, .. } => {
                self.walk_expr_lambdas(expr);
                for a in arms { if let Some(g) = &a.guard { self.walk_expr_lambdas(g); } self.walk_block_lambdas(&a.body); }
            }
            _ => {}
        }
    }
    fn walk_expr_lambdas(&mut self, e: &Expr) {
        match e {
            Expr::Lambda { body, line, col, .. } => {
                let n = format!("moro_lambda_{}_{}", line, col);
                if !self.lambda_names.contains(&n) { self.lambda_names.push(n); }
                for st in body { self.walk_stmt_lambdas(st); }
            }
            Expr::Array { elements, .. } => { for x in elements { self.walk_expr_lambdas(x); } }
            Expr::Index { target, index, .. } => { self.walk_expr_lambdas(target); self.walk_expr_lambdas(index); }
            Expr::Field { target, .. } => self.walk_expr_lambdas(target),
            Expr::StructLit { fields, .. } => { for (_, f) in fields { self.walk_expr_lambdas(f); } }
            Expr::EnumConstruct { fields, .. } => { for f in fields { self.walk_expr_lambdas(f); } }
            Expr::Call { args, .. } => { for a in args { self.walk_expr_lambdas(a); } }
            Expr::MethodCall { target, args, .. } => { self.walk_expr_lambdas(target); for a in args { self.walk_expr_lambdas(a); } }
            Expr::Unary { expr, .. } => self.walk_expr_lambdas(expr),
            Expr::Binary { left, right, .. } => { self.walk_expr_lambdas(left); self.walk_expr_lambdas(right); }
            Expr::Match { expr, arms, .. } => {
                self.walk_expr_lambdas(expr);
                for a in arms { if let Some(g) = &a.guard { self.walk_expr_lambdas(g); } self.walk_expr_lambdas(&a.body); }
            }
            Expr::Try { expr, .. } => self.walk_expr_lambdas(expr),
            Expr::IfExpr { cond, then_block, else_block, .. } => {
                self.walk_expr_lambdas(cond);
                self.walk_block_lambdas(then_block);
                self.walk_block_lambdas(else_block);
            }
            Expr::Group(inner) => self.walk_expr_lambdas(inner),
            Expr::Invoke { callee, args, .. } => { self.walk_expr_lambdas(callee); for a in args { self.walk_expr_lambdas(a); } }
            Expr::InterpolatedString(parts, _, _) => {
                for p in parts {
                    if let InterpPart::Expr(x) = p { self.walk_expr_lambdas(x); }
                }
            }
            _ => {}
        }
    }
    fn resolve_cfn(&self, key: &str) -> Option<String> {
        let imp = self.cur_module.clone().unwrap_or_default();
        self.caller_fn_names.get(&(imp, key.to_string())).cloned()
            .or_else(|| self.fn_names.get(key).cloned())
    }

    fn mangle_fn(&self, module: Option<&str>, name: &str) -> String {
        match module {
            Some(m) => format!("moro_m_{}_{}", sanitize(m), sanitize(name)),
            None => format!("moro_f_{}", sanitize(name)),
        }
    }
    fn mangle_method(&self, module: Option<&str>, ty: &str, name: &str) -> String {
        match module {
            Some(m) => format!("moro_mm_{}_{}_{}", sanitize(m), sanitize(ty), sanitize(name)),
            None => format!("moro_mt_{}_{}", sanitize(ty), sanitize(name)),
        }
    }

    fn aliases_for(&self, mpath: &str, program: &Program) -> Vec<String> {
        let mut out = Vec::new();
        let stem = module_alias(mpath);
        out.push(stem.clone());
        let mcanon = std::path::Path::new(mpath).canonicalize().unwrap_or_else(|_| std::path::PathBuf::from(mpath));
        let mut scan = |base: &std::path::Path, imports: &[ImportDecl]| {
            for imp in imports {
                if let Some(a) = &imp.alias {
                    let resolved = if std::path::Path::new(&imp.path).is_absolute() { std::path::PathBuf::from(&imp.path) } else { base.join(&imp.path) };
                    let rc = resolved.canonicalize().unwrap_or(resolved);
                    if rc == mcanon && !out.contains(a) { out.push(a.clone()); }
                }
            }
        };
        let root_base = std::path::Path::new(&self.root_path).parent().unwrap_or(std::path::Path::new("."));
        scan(root_base, &program.imports);
        for (p2, prog2) in self.modules {
            let base = std::path::Path::new(p2).parent().unwrap_or(std::path::Path::new("."));
            scan(base, &prog2.imports);
        }
        out
    }

    fn primary_for(&self, mpath: &str) -> String {
        let stem = module_alias(mpath);
        let canon = |p: &str| std::path::Path::new(p).canonicalize().map(|c| c.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string());
        let mc = canon(mpath);
        let mut same: Vec<String> = self.modules.keys().filter(|k| module_alias(k) == stem).cloned().collect();
        if !same.iter().any(|k| canon(k) != mc) { return stem; }
        same.sort_by_key(|k| canon(k));
        let idx = same.iter().position(|k| canon(k) == mc).unwrap_or(0);
        if idx == 0 { stem } else { format!("{}__m{}", stem, idx + 1) }
    }

    fn collect(&mut self, program: &Program) -> Result<(), MoroError> {
        for f in &program.functions { self.fn_names.insert(f.name.clone(), self.mangle_fn(None, &f.name)); }
        for s in &program.structs {
            for m in &s.methods { self.method_names.insert((s.name.clone(), m.name.clone()), self.mangle_method(None, &s.name, &m.name)); }
        }
        for im in &program.impls {
            for m in &im.methods { self.method_names.insert((im.name.clone(), m.name.clone()), self.mangle_method(None, &im.name, &m.name)); }
        }
        let mod_paths: Vec<String> = self.modules.keys().cloned().collect();
        for mpath in &mod_paths {
            let mprog = match self.modules.get(mpath) { Some(p) => p, None => continue };
            let aliases = self.aliases_for(mpath, program);
            let primary = aliases.first().cloned().unwrap_or_else(|| module_alias(mpath));
            for f in &mprog.functions {
                let cname = self.mangle_fn(Some(&primary), &f.name);
                self.sibling_fn_names.insert((primary.clone(), f.name.clone()), cname.clone());
                for a in &aliases { self.fn_names.insert(format!("{}::{}", a, f.name), cname.clone()); }
            }
            for s in &mprog.structs {
                for m in &s.methods {
                    let cname = self.mangle_method(Some(&primary), &s.name, &m.name);
                    for a in &aliases { self.method_names.insert((format!("{}::{}", a, s.name), m.name.clone()), cname.clone()); }
                }
            }
            for im in &mprog.impls {
                for m in &im.methods {
                    let cname = self.mangle_method(Some(&primary), &im.name, &m.name);
                    for a in &aliases { self.method_names.insert((format!("{}::{}", a, im.name), m.name.clone()), cname.clone()); }
                }
            }
        }
        { let mods: Vec<&Program> = self.modules.values().collect(); for p in mods { self.collect_lambdas_in_program(p); } }
        self.collect_lambdas_in_program(program);
        // Per-caller alias resolution: different modules may import different
        // files under the same alias; the flat fn_names map would resolve
        // both to whichever module registered last. Key: current module's
        // primary name ("" for main), value: "alias::fn" -> canonical name.
        let mut importers: Vec<(String, String, Vec<ImportDecl>)> =
            vec![(String::new(), self.root_path.clone(), program.imports.clone())];
        for mpath in self.modules.keys() {
            let primary = self.primary_for(mpath);
            importers.push((primary, mpath.clone(), self.modules.get(mpath).map(|p| p.imports.clone()).unwrap_or_default()));
        }
        for (imp_key, imp_path, imports) in &importers {
            let base = std::path::Path::new(imp_path).parent().unwrap_or(std::path::Path::new("."));
            for imp in imports {
                let resolved = if std::path::Path::new(&imp.path).is_absolute() { std::path::PathBuf::from(&imp.path) } else { base.join(&imp.path) };
                let resolved_str = resolved.to_string_lossy().to_string();
                let target = if self.modules.contains_key(&resolved_str) { Some(resolved_str.clone()) } else {
                    let rcanon = resolved.canonicalize().ok();
                    self.modules.keys().find(|k| rcanon.is_some() && std::path::Path::new(k).canonicalize().ok() == rcanon).cloned()
                };
                if let Some(target) = target {
                    let tprimary = self.primary_for(&target);
                    let mut alias_list: Vec<String> = Vec::new();
                    if let Some(a) = &imp.alias { alias_list.push(a.clone()); }
                    let stem = module_alias(&target);
                    if !alias_list.iter().any(|x| x == &stem) { alias_list.push(stem); }
                    if let Some(tprog) = self.modules.get(&target) {
                        for f in &tprog.functions {
                            let cname = self.mangle_fn(Some(&tprimary), &f.name);
                            for a in &alias_list {
                                self.caller_fn_names.insert((imp_key.clone(), format!("{}::{}", a, f.name)), cname.clone());
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn emit_forward_decls(&mut self, program: &Program) -> Result<(), MoroError> {
        let mod_paths: Vec<String> = { let mut v: Vec<_> = self.modules.keys().cloned().collect(); v.sort(); v };
        // forward decls
        for mpath in &mod_paths {
            let mprog = match self.modules.get(mpath) { Some(p) => p, None => continue };
            let primary = self.primary_for(mpath);
            for f in &mprog.functions { let n = self.mangle_fn(Some(&primary), &f.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); }
            for s in &mprog.structs { for m in &s.methods { let n = self.mangle_method(Some(&primary), &s.name, &m.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); } }
            for im in &mprog.impls { for m in &im.methods { let n = self.mangle_method(Some(&primary), &im.name, &m.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); } }
        }
        for f in &program.functions { let n = self.mangle_fn(None, &f.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); }
        for s in &program.structs { for m in &s.methods { let n = self.mangle_method(None, &s.name, &m.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); } }
        for im in &program.impls { for m in &im.methods { let n = self.mangle_method(None, &im.name, &m.name); self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv);", n)); } }
        self.wl("");
        for ln in self.lambda_names.clone() { self.wl(&format!("MoroVal {}(MoroVal* caps, size_t ncaps, MoroVal* args, size_t nargs);", ln)); }
        { let mut thunks: Vec<String> = self.fn_names.values().cloned().collect(); thunks.extend(self.sibling_fn_names.values().cloned()); thunks.sort(); thunks.dedup(); for c in &thunks { self.wl(&format!("static MoroVal moro_thunk_{}(MoroVal* caps, size_t ncaps, MoroVal* args, size_t nargs);", c)); } }
        Ok(())
    }

    fn emit_bodies(&mut self, program: &Program) -> Result<(), MoroError> {
        let mod_paths: Vec<String> = { let mut v: Vec<_> = self.modules.keys().cloned().collect(); v.sort(); v };

        for mpath in &mod_paths {
            let mprog = match self.modules.get(mpath) { Some(p) => p, None => continue };
            let primary = self.primary_for(mpath);
            self.cur_module = Some(primary.clone());
            for f in &mprog.functions { self.emit_func(&self.mangle_fn(Some(&primary), &f.name), f)?; }
            for s in &mprog.structs { for m in &s.methods { self.emit_func(&self.mangle_method(Some(&primary), &s.name, &m.name), m)?; } }
            for im in &mprog.impls { for m in &im.methods { self.emit_func(&self.mangle_method(Some(&primary), &im.name, &m.name), m)?; } }
            self.cur_module = None;
        }
        for f in &program.functions { self.emit_func(&self.mangle_fn(None, &f.name), f)?; }
        for s in &program.structs { for m in &s.methods { self.emit_func(&self.mangle_method(None, &s.name, &m.name), m)?; } }
        for im in &program.impls { for m in &im.methods { self.emit_func(&self.mangle_method(None, &im.name, &m.name), m)?; } }

        Ok(())
    }

    fn emit_main_wrapper(&mut self) {
        self.wl("#ifdef _WIN32");
        self.wl("#ifndef NOMINMAX");
        self.wl("#define NOMINMAX");
        self.wl("#endif");
        self.wl("#ifndef WIN32_LEAN_AND_MEAN");
        self.wl("#define WIN32_LEAN_AND_MEAN");
        self.wl("#endif");
        self.wl("#include <windows.h>");
        self.wl("#include <io.h>");
        self.wl("#include <fcntl.h>");
        self.wl("#else");
        self.wl("#include <pthread.h>");
        self.wl("#endif");
        self.wl("struct MoroMainArgs { int argc; char** argv; int code; };");
        self.wl("static int moro_real_main(int argc, char** argv);");
        self.wl("#ifdef _WIN32");
        self.wl("static DWORD WINAPI moro_main_thread(void* p) { struct MoroMainArgs* a = (struct MoroMainArgs*)p; a->code = moro_real_main(a->argc, a->argv); return 0; }");
        self.wl("int main(int argc, char** argv) { struct MoroMainArgs a; a.argc = argc; a.argv = argv; a.code = 1; _setmode(_fileno(stdout), _O_BINARY); _setmode(_fileno(stderr), _O_BINARY); HANDLE h = CreateThread(NULL, (size_t)256 * 1024 * 1024, moro_main_thread, &a, 0, NULL); if(!h) return moro_real_main(argc, argv); WaitForSingleObject(h, INFINITE); CloseHandle(h); return a.code; }");
        self.wl("#else");
        self.wl("static void* moro_main_thread(void* p) { struct MoroMainArgs* a = (struct MoroMainArgs*)p; a->code = moro_real_main(a->argc, a->argv); return NULL; }");
        self.wl("int main(int argc, char** argv) { struct MoroMainArgs a; a.argc = argc; a.argv = argv; a.code = 1; pthread_t th; pthread_attr_t attr; if(pthread_attr_init(&attr) != 0) return moro_real_main(argc, argv); pthread_attr_setstacksize(&attr, (size_t)256 * 1024 * 1024); if(pthread_create(&th, &attr, moro_main_thread, &a) != 0) { pthread_attr_destroy(&attr); return moro_real_main(argc, argv); } pthread_attr_destroy(&attr); pthread_join(th, NULL); return a.code; }");
        self.wl("#endif");
        self.wl("static int moro_real_main(int argc, char** argv) { moro_argc = argc > 1 ? argc - 1 : 0; moro_argv = argc > 1 ? &argv[1] : NULL; MoroVal _r = moro_f_main(0, NULL); mv_dec(&_r); return 0; }");
    }

    fn emit_all(&mut self, program: &Program) -> Result<(), MoroError> {
        self.emit_forward_decls(program)?;
        self.emit_thunks();
        self.emit_bodies(program)?;
        self.flush_lambda_defs();
        self.emit_main_wrapper();
        Ok(())
    }

    fn emit_func(&mut self, cname: &str, f: &Function) -> Result<(), MoroError> {
        self.wl(&format!("static MoroVal {}(int argc, MoroVal* argv) {{", cname));
        self.wl("    (void)argc; (void)argv;");
        // params
        let mut param_scope: Vec<(String, String)> = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let vn = self.fresh_cvar(&p.name);
            param_scope.push((p.name.clone(), vn.clone()));
            let width = Self::coerce_spec(&p.ty);
            if let Some(w) = &width && !Self::spec_has_f64(&p.ty) { self.var_widths.insert(vn.clone(), w.clone()); }
            let init = Self::coerce_width(format!("mv_inc(argv[{i}])"), width.as_deref());
            self.wl(&format!("    MoroVal {vn} __attribute__((cleanup(mv_dec))) = {init};", vn=vn, init=init));
        }
        let saved_ret_width = std::mem::replace(&mut self.cur_ret_width, f.return_type.as_ref().and_then(Self::coerce_spec));
        let mut ret_flag = false;
        let saved_scopes = std::mem::take(&mut self.scopes);
        self.scopes = vec![param_scope];
        self.emit_block(&f.body, 1, &mut ret_flag)?;
        self.scopes = saved_scopes;
        self.cur_ret_width = saved_ret_width;
        if !ret_flag {
            self.wl("    return mv_unit();");
        }
        self.wl("}");
        self.wl("");
        Ok(())
    }

    fn emit_block(&mut self, block: &Block, ind: usize, ret: &mut bool) -> Result<(), MoroError> {
        self.push_scope();
        for s in &block.stmts { self.emit_stmt(s, ind, ret)?; }
        self.pop_scope();
        Ok(())
    }

    fn pad(ind: usize) -> String { "    ".repeat(ind) }

    fn emit_stmt(&mut self, stmt: &Stmt, ind: usize, ret: &mut bool) -> Result<(), MoroError> {
        let (line, col) = stmt.line_col();
        self.wl(&format!("{}g_span_line={}; g_span_col={};", Self::pad(ind), line, col));
        self.emit_stmt_inner(stmt, ind, ret)
    }

    fn emit_stmt_inner(&mut self, stmt: &Stmt, ind: usize, ret: &mut bool) -> Result<(), MoroError> {
        let p = Self::pad(ind);
        match stmt {
            Stmt::Let { name, ty, value, .. } => {
                let v = self.emit_expr(value, ind)?;
                let mut width = ty.as_ref().and_then(Self::coerce_spec);
                if width.is_none() {
                    width = match value {
                        Expr::Int(..) => Some("mv_to_i64({})".to_string()),
                        Expr::Unary { op: UnaryOp::Neg, expr, .. } if matches!(**expr, Expr::Int(..)) => Some("mv_to_i64({})".to_string()),
                        _ => None,
                    };
                }
                let v = Self::coerce_width(v, width.as_deref());
                let n = self.define_var(name);
                if let Some(w) = &width && !ty.as_ref().map(Self::spec_has_f64).unwrap_or(false) { self.var_widths.insert(n.clone(), w.clone()); }
                self.wl(&format!("{p}MoroVal {n} __attribute__((cleanup(mv_dec))) = {v};", p=p, n=n, v=v));
            }
            Stmt::Assign { name, value, .. } => {
                let v = self.emit_expr(value, ind)?;
                let cn = self.vref(name);
                let width = self.var_widths.get(&cn).cloned();
                let v = Self::coerce_width(v, width.as_deref());
                self.wl(&format!("{p}{{ MoroVal _nv = {v}; mv_dec(&{n}); {n} = _nv; }}", p=p, v=v, n=cn));
            }
            Stmt::Block { block, .. } => { self.emit_block(block, ind, ret)?; }
            Stmt::IndexAssign { target, index, value, line, col } => {
                let ptr_opt = match target {
                    Expr::Ident(name,_,_) => Some(format!("(&{})", self.vref(name))),
                    _ => self.lvalue_ptr(target, ind),
                };
                let iv = self.emit_expr(index, ind)?;
                let vv = self.emit_expr(value, ind)?;
                if let Some(ptr) = ptr_opt {
                    self.wl(&format!("{}g_span_line={}; g_span_col={};", Self::pad(ind), line, col));
                    self.wl(&format!("{p}{{ MoroVal* _p = {ptr}; MoroVal _iv={iv}; MoroVal _vv={vv}; g_span_line={line}; g_span_col={col}; mv_index_assign(_p, _iv, _vv); mv_dec(&_iv); }}", p=p, iv=iv, vv=vv, ptr=ptr, line=line, col=col));
                } else {
                    self.wl(&format!("{p}{{ MoroVal _iv={iv}; MoroVal _vv={vv}; mv_dec(&_iv); mv_dec(&_vv); moro_panic(\"index assignment target must be a mutable variable, field, or index path in build MVP\"); }}", p=p, iv=iv, vv=vv));
                }
            }
            Stmt::FieldAssign { target, field, value, .. } => {
                let vv = self.emit_expr(value, ind)?;
                if let Some(ptr) = self.lvalue_ptr(target, ind) {
                    self.wl(&format!("{p}{{ MoroVal* _fp={ptr}; MoroVal _vv={vv}; mv_field_assign(_fp, \"{f}\", _vv); }}", p=p, vv=vv, ptr=ptr, f=field));
                } else {
                    self.wl(&format!("{p}{{ MoroVal _vv={vv}; mv_dec(&_vv); moro_panic(\"field assignment target must be a mutable variable, field, or index path in build MVP\"); }}", p=p, vv=vv));
                }
            }
            Stmt::Expr(e) => {
                let v = self.emit_expr(e, ind)?;
                self.wl(&format!("{p}{{ MoroVal _e={v}; mv_dec(&_e); }}", p=p, v=v));
            }
            Stmt::Return { value, .. } => {
                let raw = if let Some(e)=value { self.emit_expr(e, ind)? } else { "mv_unit()".to_string() };
                let v = Self::coerce_width(raw, self.cur_ret_width.as_deref());
                self.wl(&format!("{p}return {v};", p=p, v=v));
                *ret = true;
            }
            Stmt::Break { .. } => { self.wl(&format!("{p}break;", p=p)); }
            Stmt::Continue { .. } => { self.wl(&format!("{p}continue;", p=p)); }
            Stmt::If { cond, then_block, else_block, .. } => {
                let cv = self.emit_expr(cond, ind)?;
                self.wl(&format!("{p}{{ MoroVal _c={cv}; bool _b = (_c.tag==MV_BOOL && _c.as.b); mv_dec(&_c); if(_b) {{", p=p, cv=cv));
                let mut r1=false; self.emit_block(then_block, ind+1, &mut r1)?;
                if let Some(eb)=else_block { self.wl(&format!("{p}}} else {{", p=p)); let mut r2=false; self.emit_block(eb, ind+1, &mut r2)?; }
                self.wl(&format!("{p}}} }}", p=p));
            }
            Stmt::While { cond, body, .. } => {
                self.wl(&format!("{p}while(1) {{", p=p));
                let cv = self.emit_expr(cond, ind+1)?;
                self.wl(&format!("{p}    MoroVal _c={cv}; bool _b = (_c.tag==MV_BOOL && _c.as.b); mv_dec(&_c); if(!_b) break;", p=p, cv=cv));
                let mut rb=false; self.emit_block(body, ind+1, &mut rb)?;
                self.wl(&format!("{p}}}", p=p));
            }
            Stmt::For { name, iter, body, .. } => {
                let iv = self.emit_expr(iter, ind)?;
                let arr = self.tmp();
                let idx = self.tmp();
                let len = self.tmp();
                self.wl(&format!("{p}{{ MoroVal {arr} __attribute__((cleanup(mv_dec))) = {iv};", p=p, arr=arr, iv=iv));
                self.wl(&format!("{p}  long long {len} = ({arr}.tag==MV_ARRAY ? (long long){arr}.as.arr->len : 0);", p=p, len=len, arr=arr));
                self.wl(&format!("{p}  for(long long {idx}=0; {idx} < {len}; {idx}++) {{", p=p, idx=idx, len=len));
                self.push_scope();
                let vn = self.define_var(name);
                self.wl(&format!("{p}    MoroVal {vn} __attribute__((cleanup(mv_dec))) = mv_index({arr}, mv_i64({idx}));", p=p, vn=vn, arr=arr, idx=idx));
                let mut rf=false; self.emit_block(body, ind+2, &mut rf)?;
                self.pop_scope();
                self.wl(&format!("{p}  }}", p=p));
                self.wl(&format!("{p}}}", p=p));
            }
            Stmt::ForRange { name, start, end, inclusive, body, .. } => {
                let sv = self.emit_expr(start, ind)?;
                let ev = self.emit_expr(end, ind)?;
                let st = self.tmp();
                let en = self.tmp();
                let i = self.tmp();
                let p2 = Self::pad(ind+1);
                let p3 = Self::pad(ind+2);
                let cmp = if *inclusive { "<=" } else { "<" };
                self.wl(&format!("{p}{{ MoroVal {st} __attribute__((cleanup(mv_dec))) = {sv}; MoroVal {en} __attribute__((cleanup(mv_dec))) = {ev};", p=p, st=st, sv=sv, en=en, ev=ev));
                self.wl(&format!("{p2}long long {i}_start = ({st}.tag==MV_I32 ? (long long){st}.as.i32 : {st}.as.i64);", p2=p2, i=i, st=st));
                self.wl(&format!("{p2}long long {i}_end = ({en}.tag==MV_I32 ? (long long){en}.as.i32 : {en}.as.i64);", p2=p2, i=i, en=en));
                self.wl(&format!("{p2}for(long long {i}={i}_start; {i} {cmp} {i}_end; {i}++) {{", p2=p2, i=i, cmp=cmp));
                self.push_scope();
                let vn = self.define_var(name);
                self.wl(&format!("{p3}MoroVal {vn} __attribute__((cleanup(mv_dec))) = ({st}.tag==MV_I32 ? mv_i32((int32_t){i}) : mv_i64({i}));", p3=p3, vn=vn, st=st, i=i));
                let mut rf=false; self.emit_block(body, ind+2, &mut rf)?;
                self.pop_scope();
                self.wl(&format!("{p2}}}", p2=p2));
                self.wl(&format!("{p}}}", p=p));
            }
            Stmt::Match { expr, arms, .. } => {
                let ev = self.emit_expr(expr, ind)?;
                self.wl(&format!("{p}{{ MoroVal _m={ev}; bool _matched=false;", p=p, ev=ev));
                for arm in arms {
                    let cond = self.match_cond(&arm.pattern, "_m");
                    if arm.guard.is_none() {
                        self.wl(&format!("{p}    if(!_matched && ({cond})) {{ _matched=true;", p=p, cond=cond));
                    } else {
                        self.wl(&format!("{p}    if(!_matched && ({cond})) {{", p=p, cond=cond));
                    }
                                self.push_scope();
                                for pn in Self::pattern_names(&arm.pattern) { self.define_var(&pn); }
                    self.emit_match_bind(&arm.pattern, "_m", ind+2)?;
                    if let Some(guard) = &arm.guard {
                        let gv = self.emit_expr(guard, ind+2)?;
                        self.wl(&format!("{p}        if(mv_as_bool({gv})) {{ _matched=true;", p=p, gv=gv));
                        let mut rm=false; self.emit_block(&arm.body, ind+2, &mut rm)?;
                        self.wl(&format!("{p}        }}", p=p));
                    } else {
                        let mut rm=false; self.emit_block(&arm.body, ind+2, &mut rm)?;
                    }
                            self.pop_scope();
                    self.wl(&format!("{p}    }}", p=p));
                }
                self.wl(&format!("{p}    mv_dec(&_m); }}", p=p));
            }
        }
        Ok(())
    }

    fn match_cond(&self, pat: &Pattern, mv: &str) -> String {
        match pat {
            Pattern::Wildcard(_, _) => "true".to_string(),
            Pattern::Bind(_, _, _) => "true".to_string(),
            Pattern::Enum { enum_name, variant, fields, .. } => {
                let mut s = format!("{mv}.tag==MV_ENUM && mv_enum_name_eq({mv}.as.en->name,{enlit}) && strcmp({mv}.as.en->variant,{varlit})==0", mv=mv, enlit=cstr(enum_name), varlit=cstr(variant));
                for (i, sub) in fields.iter().enumerate() {
                    if matches!(sub, Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _)) { continue; }
                    let subm = format!("mv_enum_get({},{})", mv, i);
                    let sc = self.match_cond(sub, &subm);
                    s += &format!(" && ({})", sc);
                }
                s
            }
            Pattern::Struct { name, fields, .. } => {
                let mut s = format!("{mv}.tag==MV_STRUCT && strcmp({mv}.as.st->name,{lit})==0", mv=mv, lit=cstr(name));
                for (fname, sub) in fields {
                    if matches!(sub, Pattern::Wildcard(_, _) | Pattern::Bind(_, _, _)) { continue; }
                    let subm = format!("mv_field({}, {})", mv, cstr(fname));
                    let sc = self.match_cond(sub, &subm);
                    s += &format!(" && ({})", sc);
                }
                s
            }
            Pattern::None(_, _) => format!("{mv}.tag==MV_OPTION && !{mv}.as.opt->has", mv=mv),
            Pattern::Some(_,_,_) => format!("{mv}.tag==MV_OPTION && {mv}.as.opt->has", mv=mv),
            Pattern::Ok(_,_,_) => format!("{mv}.tag==MV_RESULT && {mv}.as.res->ok", mv=mv),
            Pattern::Err(_,_,_) => format!("{mv}.tag==MV_RESULT && !{mv}.as.res->ok", mv=mv),
            Pattern::Int(v, _, _) => format!("((int64_t){mv}.as.i32=={v}LL && {mv}.tag==MV_I32) || ({mv}.tag==MV_I64 && {mv}.as.i64=={v}LL)", mv=mv, v=v),
            Pattern::Str(s, _, _) => format!("{mv}.tag==MV_STRING && {mv}.as.str->len=={ln} && memcmp({mv}.as.str->data, {lit}, {ln})==0", mv=mv, ln=s.len(), lit=cstr(s)),
            Pattern::Bool(b, _, _) => format!("{mv}.tag==MV_BOOL && {mv}.as.b=={}", if *b { "true" } else { "false" }, mv=mv),
        }
    }
    fn emit_match_bind(&mut self, pat: &Pattern, mv: &str, ind: usize) -> Result<(), MoroError> {
        let p = Self::pad(ind);
        match pat {
            Pattern::Bind(name,_,_) => {
                self.wl(&format!("{p}MoroVal {n} __attribute__((cleanup(mv_dec))) = mv_inc({mv});", p=p, n=self.vref(name), mv=mv));
            }
            Pattern::Some(name,_,_) | Pattern::Ok(name,_,_) | Pattern::Err(name,_,_) => {
                let src = if matches!(pat, Pattern::Some(_,_,_)) { format!("{mv}.as.opt->val") } else { format!("{mv}.as.res->val") };
                self.wl(&format!("{p}MoroVal {n} __attribute__((cleanup(mv_dec))) = mv_inc({src});", p=p, n=self.vref(name), src=src));
            }
            Pattern::Enum { fields, .. } => {
                for (i, sub) in fields.iter().enumerate() {
                    if matches!(sub, Pattern::Wildcard(_, _)) { continue; }
                    let subm = format!("mv_enum_get({},{})", mv, i);
                    self.emit_match_bind(sub, &subm, ind)?;
                }
            }
            Pattern::Struct { fields, .. } => {
                for (fname, sub) in fields {
                    if matches!(sub, Pattern::Wildcard(_, _)) { continue; }
                    let subm = format!("mv_field({}, {})", mv, cstr(fname));
                    self.emit_match_bind(sub, &subm, ind)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn lvalue_ptr(&mut self, base: &Expr, ind: usize) -> Option<String> {
        match base {
            Expr::Ident(name,_,_) => Some(format!("(&{})", self.vref(name))),
            Expr::SelfVal(_,_) => Some(format!("(&{})", self.vref("self"))),
            Expr::Field { target, field, .. } => {
                let inner = self.lvalue_ptr(target, ind)?;
                Some(format!("mv_field_ptr({}, \"{}\")", inner, field))
            }
            Expr::Index { target, index, line, col } => {
                let inner = self.lvalue_ptr(target, ind)?;
                let iv_raw = self.emit_expr(index, ind).ok()?;
                let iv = self.tmp();
                self.wl(&format!("{}MoroVal {} = {};", Self::pad(ind), iv, iv_raw));
                Some(format!("({{ g_span_line={}; g_span_col={}; mv_index_ptr({}, {}); }})", line, col, inner, iv))
            }
            _ => None,
        }
    }

    fn emit_block_value(&mut self, block: &Block, tmp: &str, ind: usize) -> Result<(), MoroError> {
        let p = Self::pad(ind);
        self.push_scope();
        let n = block.stmts.len();
        for (i, stmt) in block.stmts.iter().enumerate() {
            let is_last = i + 1 == n;
            if is_last
                && let Stmt::Expr(e) = stmt {
                    let ev = self.emit_expr(e, ind)?;
                    self.wl(&format!("{p}mv_dec(&{tmp}); {tmp} = {ev};", p=p, tmp=tmp, ev=ev));
                    continue;
                }
            let mut r = false;
            self.emit_stmt(stmt, ind, &mut r)?;
        }
        self.pop_scope();
        Ok(())
    }

    fn emit_expr(&mut self, expr: &Expr, ind: usize) -> Result<String, MoroError> {
        Ok(match expr {
            Expr::Int(v,_,_) => { if *v >= i32::MIN as i64 && *v <= i32::MAX as i64 { format!("mv_i32({})", v) } else { format!("mv_i64({}LL)", v) } },
            Expr::Float(v,_,_) => { if v.is_nan() { "mv_f64(NAN)".to_string() } else if v.is_infinite() { if *v > 0.0 { "mv_f64(INFINITY)".to_string() } else { "mv_f64(-INFINITY)".to_string() } } else { format!("mv_f64({:?})", v) } },
            Expr::Bool(v,_,_) => format!("mv_bool({})", if *v {"true"} else {"false"}),
            Expr::String(s,_,_) => format!("mv_string_lit({}, {})", cstr(s), s.len()),
            Expr::InterpolatedString(parts,_,_) => {
                // Evaluate parts left-to-right into an accumulator temp.
                // (Nested mv_add(...) call arguments would be evaluated in
                // unspecified order by the C compiler.)
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_string(\"\");", Self::pad(ind), tmp));
                for p in parts {
                    let pv = match p {
                        crate::ast::InterpPart::Lit(s) => format!("mv_string_lit({}, {})", cstr(s), s.len()),
                        crate::ast::InterpPart::Expr(e) => {
                            let ev = self.emit_expr(e, ind)?;
                            format!("mv_to_string({})", ev)
                        }
                    };
                    self.wl(&format!("{}{{ MoroVal _pv={pv}; MoroVal _nv=mv_add({tmp}, _pv); mv_dec(&{tmp}); {tmp}=_nv; mv_dec(&_pv); }}", Self::pad(ind), pv=pv, tmp=tmp));
                }
                format!("mv_inc({})", tmp)
            },
            Expr::Ident(name, _, _) => {
                if self.visible_vars().iter().any(|v| v == name) { format!("mv_inc({})", self.vref(name)) }
                else if let Some(cn) = self.cur_module.as_ref().and_then(|p| self.sibling_fn_names.get(&(p.clone(), name.clone()))) { format!("mv_closure_new(moro_thunk_{}, NULL, 0)", cn) }
                else if let Some(cn) = self.fn_names.get(name) { format!("mv_closure_new(moro_thunk_{}, NULL, 0)", cn) }
                else { format!("mv_inc({})", self.vref(name)) }
            }
            Expr::SelfVal(_,_) => format!("mv_inc({})", self.vref("self")),
            Expr::Array { elements, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_array_empty();", Self::pad(ind), tmp));
                for e in elements {
                    let ev = self.emit_expr(e, ind)?;
                    // literal ints default to i64 (matches interpreter); typed [i32] bindings retag via mv_coerce_i32
                    let ev = match e {
                        Expr::Int(..) => format!("mv_to_i64({ev})"),
                        Expr::Unary { op: UnaryOp::Neg, expr, .. } if matches!(**expr, Expr::Int(..)) => format!("mv_to_i64({ev})"),
                        _ => ev,
                    };
                    self.wl(&format!("{}{{ MoroVal _ev={}; mv_push(&{}, _ev); }}", Self::pad(ind), ev, tmp));
                }
                format!("mv_inc({})", tmp)
            }
            Expr::Index { target, index, line, col } => {
                let t = self.emit_expr(target, ind)?; let i = self.emit_expr(index, ind)?;
                let tt = self.tmp(); let it = self.tmp();
                format!("({{ MoroVal {tt} = {t}; MoroVal {it} = {i}; g_span_line={line}; g_span_col={col}; mv_index({tt},{it}); }})", tt=tt, it=it, t=t, i=i, line=line, col=col)
            }
            Expr::Field { target, field, .. } => {
                let t = self.emit_expr(target, ind)?;
                format!("mv_field({t}, \"{f}\")", t=t, f=field)
            }
            Expr::EnumConstruct { enum_name, variant, fields, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_enum_new({}, {}, {});", Self::pad(ind), tmp, cstr(enum_name), cstr(variant), fields.len()));
                for (i, fexpr) in fields.iter().enumerate() {
                    let fv = self.emit_expr(fexpr, ind)?;
                    // literal ints default to i64 (matches interpreter); typed bindings retag via mv_coerce_i32
                    let fv = match fexpr {
                        Expr::Int(..) => format!("mv_to_i64({fv})"),
                        Expr::Unary { op: UnaryOp::Neg, expr, .. } if matches!(**expr, Expr::Int(..)) => format!("mv_to_i64({fv})"),
                        _ => fv,
                    };
                    self.wl(&format!("{}mv_enum_set(&{}, {}, {});", Self::pad(ind), tmp, i, fv));
                }
                format!("mv_inc({})", tmp)
            }
            Expr::StructLit { name, fields, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_struct_new(\"{}\", {});", Self::pad(ind), tmp, name, fields.len()));
                for (i,(fname, fexpr)) in fields.iter().enumerate() {
                    let fv = self.emit_expr(fexpr, ind)?;
                    // literal ints default to i64 (matches interpreter, incl. struct fields: no coercion at construction)
                    let fv = match fexpr {
                        Expr::Int(..) => format!("mv_to_i64({fv})"),
                        Expr::Unary { op: UnaryOp::Neg, expr, .. } if matches!(**expr, Expr::Int(..)) => format!("mv_to_i64({fv})"),
                        _ => fv,
                    };
                    self.wl(&format!("{}mv_struct_set(&{}, {}, \"{}\", {});", Self::pad(ind), tmp, i, fname, fv));
                }
                format!("mv_inc({})", tmp)
            }
            Expr::Unary { op, expr, line, col } => {
                let v = self.emit_expr(expr, ind)?;
                let vt = self.tmp();
                let call = match op { UnaryOp::Neg => format!("mv_neg({vt})"), UnaryOp::Not => format!("mv_not({vt})") };
                format!("({{ MoroVal {vt} = {v}; g_span_line={line}; g_span_col={col}; {call}; }})", vt=vt, v=v, call=call)
            }
            Expr::Binary { left, op, right, line, col } => {
                match op {
                    BinaryOp::And => {
                        let l = self.emit_expr(left, ind)?;
                        let id = self.tmp; self.tmp += 1;
                        let r = self.emit_expr(right, ind)?;
                        format!("({{ MoroVal _and{id} = {l}; g_span_line={line}; g_span_col={col}; mv_as_bool(_and{id}) ? mv_bool(mv_as_bool({r})) : _and{id}; }})", id=id, l=l, r=r, line=line, col=col)
                    }
                    BinaryOp::Or => {
                        let l = self.emit_expr(left, ind)?;
                        let id = self.tmp; self.tmp += 1;
                        let r = self.emit_expr(right, ind)?;
                        format!("({{ MoroVal _or{id} = {l}; g_span_line={line}; g_span_col={col}; mv_as_bool(_or{id}) ? _or{id} : mv_bool(mv_as_bool({r})); }})", id=id, l=l, r=r, line=line, col=col)
                    }
                    _ => {
                        let l = self.emit_expr(left, ind)?;
                        let id = self.tmp; self.tmp += 1;
                        let r = self.emit_expr(right, ind)?;
                        let bl = format!("_bl{id}"); let br = format!("_br{id}");
                        let comb = match op {
                            BinaryOp::Add => format!("mv_add({bl},{br})"),
                            BinaryOp::Sub => format!("mv_sub({bl},{br})"),
                            BinaryOp::Mul => format!("mv_mul({bl},{br})"),
                            BinaryOp::Div => format!("mv_div({bl},{br})"),
                            BinaryOp::Mod => format!("mv_mod({bl},{br})"),
                            BinaryOp::Eq  => format!("mv_bool(mv_eq({bl},{br}))"),
                            BinaryOp::NotEq => format!("mv_bool(!mv_eq({bl},{br}))"),
                            BinaryOp::Lt  => format!("mv_bool(mv_lt({bl},{br}))"),
                            BinaryOp::LtEq  => format!("mv_bool(!mv_lt({br},{bl}))"),
                            BinaryOp::Gt  => format!("mv_bool(mv_lt({br},{bl}))"),
                            BinaryOp::GtEq  => format!("mv_bool(!mv_lt({bl},{br}))"),
                            BinaryOp::And | BinaryOp::Or => unreachable!(),
                        };
                        format!("({{ MoroVal {bl} = {l}; MoroVal {br} = {r}; g_span_line={line}; g_span_col={col}; {comb}; }})", bl=bl, br=br, l=l, r=r, comb=comb, line=line, col=col)
                    }
                }
            }
            Expr::Lambda { params, ret_ty, body, line, col } => {
                let caps = self.visible_vars();
                let lname = format!("moro_lambda_{}_{}", line, col);
                self.emit_lambda_def(&lname, &caps, params, ret_ty.as_ref(), body)?;
                if caps.is_empty() {
                    format!("mv_closure_new({}, NULL, 0)", lname)
                } else {
                    let arr = self.tmp();
                    let vals: Vec<String> = caps.iter().map(|c| format!("mv_inc({})", self.vref(c))).collect();
                    self.wl(&format!("{}MoroVal {}[{}] = {{{}}};", Self::pad(ind), arr, caps.len(), vals.join(", ")));
                    format!("mv_closure_new({}, {}, {})", lname, arr, caps.len())
                }
            }
            Expr::Invoke { callee, args, line, col } => {
                let cv = self.emit_expr(callee, ind)?;
                let ct = self.tmp();
                self.wl(&format!("{}MoroVal {} = {};", Self::pad(ind), ct, cv));
                let mut av = Vec::new();
                for a in args { av.push(self.emit_expr(a, ind)?); }
                let arr = self.tmp();
                self.wl(&format!("{}MoroVal {}[{}] = {{{}}};", Self::pad(ind), arr, av.len().max(1), if av.is_empty() { "mv_unit()".to_string() } else { av.join(", ") }));
                format!("({{ g_span_line={line}; g_span_col={col}; mv_call_closure({}, {}, {}); }})", ct, arr, av.len())
            }
            Expr::Call { module, callee, args, line, col } => {
                self.emit_call(module.as_deref(), callee, args, ind, *line, *col)?
            }
            Expr::MethodCall { target, method, args, line, col } => {
                self.emit_method_call(target, method, args, ind, *line, *col)?
            }
            Expr::Try { expr, line, col } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                let iv = self.emit_expr(expr, ind)?;
                self.wl(&format!("{}g_span_line={line}; g_span_col={col};", Self::pad(ind), line=line, col=col));
                self.wl(&format!("{}{{ MoroVal _t={iv};", Self::pad(ind), iv=iv));
                self.wl(&format!("{}    if(_t.tag==MV_RESULT && _t.as.res->ok) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_t.as.res->val); }}", Self::pad(ind), tmp=tmp));
                self.wl(&format!("{}    else if(_t.tag==MV_RESULT) {{ MoroVal _e=mv_result_err(mv_inc(_t.as.res->val)); mv_dec(&_t); return _e; }}", Self::pad(ind)));
                self.wl(&format!("{}    else if(_t.tag==MV_OPTION && _t.as.opt->has) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_t.as.opt->val); }}", Self::pad(ind), tmp=tmp));
                self.wl(&format!("{}    else if(_t.tag==MV_OPTION) {{ mv_dec(&_t); return mv_option_none(); }}", Self::pad(ind)));
                self.wl(&format!("{}    else {{ mv_dec(&_t); moro_panic(\"`?` expects Option or Result\"); }}", Self::pad(ind)));
                self.wl(&format!("{}    mv_dec(&_t); }}", Self::pad(ind)));
                format!("mv_inc({})", tmp)
            }
            Expr::IfExpr { cond, then_block, else_block, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                let cv = self.emit_expr(cond, ind)?;
                self.wl(&format!("{}{{ MoroVal _c={cv}; if(mv_as_bool(_c)) {{", Self::pad(ind), cv=cv));
                self.emit_block_value(then_block, &tmp, ind+1)?;
                self.wl(&format!("{}}} else {{", Self::pad(ind)));
                self.emit_block_value(else_block, &tmp, ind+1)?;
                self.wl(&format!("{}}}", Self::pad(ind)));
                self.wl(&format!("{}mv_dec(&_c); }}", Self::pad(ind)));
                format!("mv_inc({})", tmp)
            }
            Expr::Block { block, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                self.emit_block_value(block, &tmp, ind)?;
                format!("mv_inc({})", tmp)
            }
            Expr::Match { expr, arms, .. } => {
                let tmp = self.tmp();
                self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                let ev = self.emit_expr(expr, ind)?;
                self.wl(&format!("{}{{ MoroVal _m={ev}; bool _matched=false;", Self::pad(ind), ev=ev));
                for arm in arms {
                    let cond = self.match_cond(&arm.pattern, "_m");
                    if arm.guard.is_none() {
                        self.wl(&format!("{}    if(!_matched && ({cond})) {{ _matched=true;", Self::pad(ind), cond=cond));
                    } else {
                        self.wl(&format!("{}    if(!_matched && ({cond})) {{", Self::pad(ind), cond=cond));
                    }
                                self.push_scope();
                                for pn in Self::pattern_names(&arm.pattern) { self.define_var(&pn); }
                    self.emit_match_bind(&arm.pattern, "_m", ind+2)?;
                    if let Some(guard) = &arm.guard {
                        let gv = self.emit_expr(guard, ind+2)?;
                        self.wl(&format!("{}        if(mv_as_bool({gv})) {{ _matched=true;", Self::pad(ind), gv=gv));
                        let bv = self.emit_expr(&arm.body, ind+2)?;
                        self.wl(&format!("{}            mv_dec(&{tmp}); {tmp} = {bv};", Self::pad(ind), tmp=tmp, bv=bv));
                        self.wl(&format!("{}        }}", Self::pad(ind)));
                    } else {
                        let bv = self.emit_expr(&arm.body, ind+2)?;
                        self.wl(&format!("{}        mv_dec(&{tmp}); {tmp} = {bv};", Self::pad(ind), tmp=tmp, bv=bv));
                    }
                            self.pop_scope();
                    self.wl(&format!("{}    }}", Self::pad(ind)));
                }
                self.wl(&format!("{}    mv_dec(&_m); }}", Self::pad(ind)));
                format!("mv_inc({})", tmp)
            }
            Expr::Group(inner) => self.emit_expr(inner, ind)?,
        })
    }

    fn seq_args<F: Fn(&[String]) -> String>(&mut self, exprs: &[String], f: F) -> String {
        let id = self.tmp; self.tmp += 1;
        let mut temps = Vec::new();
        let mut decls = String::new();
        for (i, e) in exprs.iter().enumerate() {
            let t = format!("_ba{id}_{i}");
            decls.push_str(&format!("MoroVal {t} = {e}; "));
            temps.push(t);
        }
        format!("({{ {decls}{call}; }})", call = f(&temps))
    }

    fn emit_call(&mut self, module: Option<&str>, callee: &str, args: &[Expr], ind: usize, line: usize, col: usize) -> Result<String, MoroError> {
        self.wl(&format!("{}g_span_line={}; g_span_col={};", Self::pad(ind), line, col));
        if module.is_none() && self.visible_vars().iter().any(|v| v.as_str() == callee) {
            let pad = Self::pad(ind);
            let mut av = Vec::new();
            for a in args { av.push(self.emit_expr(a, ind)?); }
            let arr = self.tmp();
            self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", pad, arr=arr, n=av.len().max(1), vals=if av.is_empty() { "mv_unit()".to_string() } else { av.join(", ") }));
            return Ok(format!("mv_call_closure(mv_inc({}), {}, {})", self.vref(callee), arr, av.len()));
        }
        // builtins
        if module.is_none() && !self.fn_names.contains_key(callee) && !self.cur_module.as_ref().map(|p| self.sibling_fn_names.contains_key(&(p.clone(), callee.to_string()))).unwrap_or(false) {
            match callee {
                "print" => {
                    let mut av = Vec::new();
                    for a in args { av.push(self.emit_expr(a, ind)?); }
                    let mut tv = Vec::new();
                    for a in &av { let t = self.tmp(); self.wl(&format!("{}MoroVal {} = {};", Self::pad(ind), t, a)); tv.push(t); }
                    let tmp = self.tmp();
                    self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                    let list = tv.join(", ");
                    self.wl(&format!("{}mv_print({}, {});", Self::pad(ind), tv.len(), if list.is_empty() { "".to_string() } else { list }));
                    return Ok(format!("mv_inc({})", tmp));
                }
                "len" => { let a = self.emit_expr(&args[0], ind)?; return Ok(format!("mv_len({a})")); }
                "is_empty" => { let a = self.emit_expr(&args[0], ind)?; return Ok(format!("mv_is_empty({a})")); }
                "clone" => { let a = self.emit_expr(&args[0], ind)?; return Ok(format!("mv_clone({a})")); }
                "map_new" => { return Ok("mv_map_create()".to_string()); }
                "map_insert" => { let a=self.emit_expr(&args[0],ind)?; let k=self.emit_expr(&args[1],ind)?; let v=self.emit_expr(&args[2],ind)?; return Ok(self.seq_args(&[a,k,v], |t| format!("mv_map_insert({}, {}, {})", t[0], t[1], t[2]))); }
                "map_get" => { let a=self.emit_expr(&args[0],ind)?; let k=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,k], |t| format!("mv_map_get({}, {})", t[0], t[1]))); }
                "map_contains" => { let a=self.emit_expr(&args[0],ind)?; let k=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,k], |t| format!("mv_map_contains({}, {})", t[0], t[1]))); }
                "map_remove" => { let a=self.emit_expr(&args[0],ind)?; let k=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,k], |t| format!("mv_map_remove({}, {})", t[0], t[1]))); }
                "map_keys" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_map_keys({a})")); }
                "map_values" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_map_values({a})")); }
                "sort" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_sort({a})")); }
                "reverse" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_reverse({a})")); }
                "sqrt" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_sqrt({a})")); }
                "push" => {
                    match &args[0] {
                        Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                            if let Some(ptr) = self.lvalue_ptr(&args[0], ind) {
                                let av = self.emit_expr(&args[1], ind)?;
                                return Ok(format!("({{ MoroVal* _pp = {ptr}; MoroVal _av = {av}; mv_push(_pp, _av); }})", ptr=ptr, av=av));
                            }
                            let av = self.emit_expr(&args[1], ind)?;
                            return Ok(format!("({{ mv_dec(&{av}); moro_panic(\"push() target must be a mutable array place\"); mv_unit(); }})", av=av));
                        }
                        _ => { let av = self.emit_expr(&args[1], ind)?; return Ok(format!("({{ mv_dec(&{av}); moro_panic(\"push() target must be a mutable array place\"); mv_unit(); }})", av=av)); }
                    }
                }
                "pop" => {
                    match &args[0] {
                        Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                            if let Some(ptr) = self.lvalue_ptr(&args[0], ind) {
                                return Ok(format!("mv_pop({ptr})", ptr=ptr));
                            }
                            return Ok("({ moro_panic(\"pop() target must be a mutable array place\"); mv_option_none(); })".to_string());
                        }
                        _ => return Ok("({ moro_panic(\"pop() target must be a mutable array place\"); mv_option_none(); })".to_string()),
                    }
                }

                "is_some" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_bool(({a}).tag==MV_OPTION && ({a}).as.opt->has)", a=a)); }
                "is_none" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_bool(({a}).tag==MV_OPTION && !({a}).as.opt->has)", a=a)); }
                "is_ok" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_bool(({a}).tag==MV_RESULT && ({a}).as.res->ok)", a=a)); }
                "is_err" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_bool(({a}).tag==MV_RESULT && !({a}).as.res->ok)", a=a)); }
                "unwrap_or" => {
                    let ov = self.emit_expr(&args[0], ind)?; let dv = self.emit_expr(&args[1], ind)?;
                    let tmp = self.tmp();
                    self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                    self.wl(&format!("{}{{ MoroVal _o={ov}; MoroVal _d={dv}; if(_o.tag==MV_OPTION && _o.as.opt->has) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_o.as.opt->val); mv_dec(&_d); }} else {{ mv_dec(&{tmp}); {tmp}=_d; }} mv_dec(&_o); }}", Self::pad(ind), ov=ov, dv=dv, tmp=tmp));
                    return Ok(format!("mv_inc({tmp})", tmp=tmp));
                }
                "ok_or" => {
                    let ov = self.emit_expr(&args[0], ind)?; let ev = self.emit_expr(&args[1], ind)?;
                    let tmp = self.tmp();
                    self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                    self.wl(&format!("{}{{ MoroVal _o={ov}; MoroVal _e={ev}; if(_o.tag==MV_OPTION && _o.as.opt->has) {{ mv_dec(&{tmp}); {tmp}=mv_result_ok(mv_inc(_o.as.opt->val)); mv_dec(&_e); }} else {{ mv_dec(&{tmp}); {tmp}=mv_result_err(_e); }} mv_dec(&_o); }}", Self::pad(ind), ov=ov, ev=ev, tmp=tmp));
                    return Ok(format!("mv_inc({tmp})", tmp=tmp));
                }
                "unwrap" => {
                    let ov = self.emit_expr(&args[0], ind)?;
                    let tmp = self.tmp();
                    self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                    self.wl(&format!("{}{{ MoroVal _o={ov}; g_span_line={line}; g_span_col={col}; if(_o.tag==MV_OPTION && _o.as.opt->has) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_o.as.opt->val); mv_dec(&_o); }} else if(_o.tag==MV_OPTION) {{ mv_dec(&_o); moro_panic(\"unwrap() called on None\"); }} else if(_o.tag==MV_RESULT && _o.as.res->ok) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_o.as.res->val); mv_dec(&_o); }} else if(_o.tag==MV_RESULT) {{ mv_err_prefix(); fprintf(stderr, \"RuntimeError: unwrap() called on Err(\"); mv_fprint_val(stderr, _o.as.res->val); fprintf(stderr, \")\\n\"); mv_dec(&_o); exit(1); }} else {{ mv_dec(&_o); moro_panic(\"unwrap() expects Option or Result\"); }} }}", Self::pad(ind), ov=ov, tmp=tmp));
                    return Ok(format!("mv_inc({tmp})", tmp=tmp));
                }
                "expect" => {
                    let ov = self.emit_expr(&args[0], ind)?; let mv = self.emit_expr(&args[1], ind)?;
                    let tmp = self.tmp();
                    self.wl(&format!("{}MoroVal {} __attribute__((cleanup(mv_dec))) = mv_unit();", Self::pad(ind), tmp));
                    self.wl(&format!("{}{{ MoroVal _o={ov}; MoroVal _m={mv}; g_span_line={line}; g_span_col={col}; const char* _msg = (_m.tag==MV_STRING && _m.as.str)?_m.as.str->data:\"expect() msg must be string\"; if(_o.tag==MV_OPTION && _o.as.opt->has) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_o.as.opt->val); mv_dec(&_o); mv_dec(&_m); }} else if(_o.tag==MV_OPTION) {{ mv_dec(&_o); moro_panicf(\"expect(): %s\", _msg); mv_dec(&_m); }} else if(_o.tag==MV_RESULT && _o.as.res->ok) {{ mv_dec(&{tmp}); {tmp}=mv_inc(_o.as.res->val); mv_dec(&_o); mv_dec(&_m); }} else if(_o.tag==MV_RESULT) {{ mv_err_prefix(); fprintf(stderr, \"RuntimeError: expect(): %s: Err(\", _msg); mv_fprint_val(stderr, _o.as.res->val); fprintf(stderr, \")\\n\"); mv_dec(&_o); mv_dec(&_m); exit(1); }} else {{ mv_dec(&_o); mv_dec(&_m); moro_panic(\"expect() expects Option or Result\"); }} }}", Self::pad(ind), ov=ov, mv=mv, tmp=tmp));
                    return Ok(format!("mv_inc({tmp})", tmp=tmp));
                }
                "Some" => { let a=Self::lit_i64(&args[0], self.emit_expr(&args[0],ind)?); return Ok(format!("mv_option_some({a})")); }
                "None" => { return Ok("mv_option_none()".to_string()); }
                "Ok" => { let a=Self::lit_i64(&args[0], self.emit_expr(&args[0],ind)?); return Ok(format!("mv_result_ok({a})")); }
                "Err" => { let a=Self::lit_i64(&args[0], self.emit_expr(&args[0],ind)?); return Ok(format!("mv_result_err({a})")); }
                "read_file" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_read_file({a})")); }
                "write_file" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_write_file({}, {})", t[0], t[1]))); }
                "file_exists" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_file_exists({a})")); }
                "args" => { return Ok("mv_args()".to_string()); }
                "env_get" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_env_get({a})")); }
                "read_line" => { return Ok("mv_read_line()".to_string()); }
                "exit" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_exit({a})")); }
                "panic" => { let a=self.emit_expr(&args[0],ind)?; return Ok(self.seq_args(&[a], |t| format!("g_span_line={}; g_span_col={}; mv_panic_msg(mv_inc({}))", line, col, t[0]))); }
                "assert" => {
                    let cond=self.emit_expr(&args[0],ind)?;
                    if args.len()==2 { let msg=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[cond,msg], |t| format!("g_span_line={}; g_span_col={}; mv_assert(mv_inc({}), mv_inc({}))", line, col, t[0], t[1]))); }
                    return Ok(self.seq_args(&[cond], |t| format!("g_span_line={}; g_span_col={}; mv_assert(mv_inc({}), mv_string(\"assertion failed\"))", line, col, t[0])));
                }
                "abs" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_abs({a})")); }
                "min" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_min({}, {})", t[0], t[1]))); }
                "max" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_max({}, {})", t[0], t[1]))); }
                "clamp" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; let c=self.emit_expr(&args[2],ind)?; return Ok(self.seq_args(&[a,b,c], |t| format!("mv_clamp({}, {}, {})", t[0], t[1], t[2]))); }
                "sign" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_sign({a})")); }
                "pow" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_pow({}, {})", t[0], t[1]))); }
                "to_string" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_to_string({a})")); }
                "contains" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_contains({}, {})", t[0], t[1]))); }
                "starts_with" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_starts_with({}, {})", t[0], t[1]))); }
                "ends_with" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_ends_with({}, {})", t[0], t[1]))); }
                "trim" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_trim({a})")); }
                "to_upper" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_to_upper({a})")); }
                "to_lower" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_to_lower({a})")); }
                "repeat" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("g_span_line={}; g_span_col={}; mv_repeat({}, {})", line, col, t[0], t[1]))); }
                "replace" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; let c=self.emit_expr(&args[2],ind)?; return Ok(self.seq_args(&[a,b,c], |t| format!("mv_replace({}, {}, {})", t[0], t[1], t[2]))); }
                "split" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_split({}, {})", t[0], t[1]))); }
                "join" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_join({}, {})", t[0], t[1]))); }
                "char_at" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_char_at({}, {})", t[0], t[1]))); }
                "substring" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; let c=self.emit_expr(&args[2],ind)?; return Ok(self.seq_args(&[a,b,c], |t| format!("g_span_line={}; g_span_col={}; mv_substring({}, {}, {})", line, col, t[0], t[1], t[2]))); }
                "index_of" => { let a=self.emit_expr(&args[0],ind)?; let b=self.emit_expr(&args[1],ind)?; return Ok(self.seq_args(&[a,b], |t| format!("mv_index_of({}, {})", t[0], t[1]))); }
                "parse_int" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_parse_int({a})")); }
                "parse_float" => { let a=self.emit_expr(&args[0],ind)?; return Ok(format!("mv_parse_float({a})")); }
                _ => {}
            }
        }
        let cname = if let Some(m) = module {
            let key = format!("{}::{}", m, callee);
            self.resolve_cfn(&key).unwrap_or_else(|| self.mangle_fn(Some(m), callee))
        }
            else if let Some(p) = &self.cur_module {
                if let Some(cn) = self.sibling_fn_names.get(&(p.clone(), callee.to_string())) { cn.clone() }
                else if let Some(cn) = self.fn_names.get(callee) { cn.clone() }
                else { self.mangle_fn(None, callee) }
            } else { self.mangle_fn(None, callee) };
        let mut av = Vec::new();
        for a in args { av.push(self.emit_expr(a, ind)?); }
        let arr = self.tmp();
        self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", Self::pad(ind), arr=arr, n=av.len().max(1), vals=if av.is_empty(){"mv_unit()".to_string()} else {av.join(", ")}));
        Ok(format!("{cname}({n}, {arr})", cname=cname, n=av.len(), arr=arr))
    }

    fn emit_method_call(&mut self, target: &Expr, method: &str, args: &[Expr], ind: usize, line: usize, col: usize) -> Result<String, MoroError> {
        self.wl(&format!("{}g_span_line={}; g_span_col={};", Self::pad(ind), line, col));
        // module function call: alias.func() parsed as MethodCall in parser? or module call - we handle both
        if let Expr::Ident(name,_,_) = target {
            // could be module alias call? check if module alias exists by scanning imports - easier: check fn_names key
            let key = format!("{}::{}", name, method);
            if let Some(cname) = self.resolve_cfn(&key) {
                let mut av = Vec::new();
                for a in args { av.push(self.emit_expr(a, ind)?); }
                let arr = self.tmp();
                self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", Self::pad(ind), arr=arr, n=av.len().max(1), vals=if av.is_empty(){"mv_unit()".to_string()} else {av.join(", ")}));
                return Ok(format!("{cname}({n}, {arr})", cname=cname, n=av.len(), arr=arr));
            }
        }
        // instance/static method: find by type name? We don't have type info here. 
        // Try to resolve static: target is Ident that is a known struct name
        if let Expr::Ident(tname,_,_) = target
            && let Some(cname) = self.method_names.get(&(tname.clone(), method.to_string())).cloned() {
            let mut av = Vec::new();
            for a in args { av.push(self.emit_expr(a, ind)?); }
            let arr = self.tmp();
            self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", Self::pad(ind), arr=arr, n=av.len().max(1), vals=if av.is_empty(){"mv_unit()".to_string()} else {av.join(", ")}));
            return Ok(format!("{cname}({n}, {arr})", cname=cname, n=av.len(), arr=arr));
        }
        // Instance method: typecheck has resolved validity; dispatch by known method candidates.
        // If multiple types define the same method name, dispatch by runtime struct name.
        let mut candidates: Vec<(String, String)> = self.method_names.iter().filter(|((_,m),_)| m==method).map(|((ty,_), cname)| (ty.clone(), cname.clone())).collect();
        candidates.sort();
        candidates.dedup_by(|a, b| a.1 == b.1);
        let dot_names = ["len","trim","split","replace","contains","starts_with","ends_with","char_at","substring","index_of","parse_int","parse_float","is_empty","keys","values","reverse","clone","push","pop"];
        let is_dot = dot_names.contains(&method);
        if is_dot && candidates.is_empty() {
            if method == "push" {
                match target {
                    Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                        if let Some(ptr) = self.lvalue_ptr(target, ind) {
                            let av = self.emit_expr(&args[0], ind)?;
                            return Ok(format!("({{ MoroVal* _pp = {ptr}; MoroVal _av = {av}; mv_push(_pp, _av); }})", ptr=ptr, av=av));
                        }
                        let av = self.emit_expr(&args[0], ind)?;
                        return Ok(format!("({{ mv_dec(&{av}); moro_panic(\"push() method target must be a mutable array place\"); mv_unit(); }})", av=av));
                    }
                    _ => { let av = self.emit_expr(&args[0], ind)?; return Ok(format!("({{ mv_dec(&{av}); moro_panic(\"push() method target must be a mutable array place\"); mv_unit(); }})", av=av)); }
                }
            }
            if method == "pop" {
                match target {
                    Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                        if let Some(ptr) = self.lvalue_ptr(target, ind) {
                            return Ok(format!("mv_pop({ptr})", ptr=ptr));
                        }
                        return Ok("({ moro_panic(\"pop() method target must be a mutable array place\"); mv_option_none(); })".to_string());
                    }
                    _ => return Ok("({ moro_panic(\"pop() method target must be a mutable array place\"); mv_option_none(); })".to_string()),
                }
            }
            let tv = self.emit_expr(target, ind)?;
            let mut av2 = vec![tv];
            for a in args { av2.push(self.emit_expr(a, ind)?); }
            let arr = self.tmp();
            self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", Self::pad(ind), arr=arr, n=av2.len().max(1), vals=av2.join(", ")));
            return Ok(format!("({{ g_span_line={line}; g_span_col={col}; mv_dot_method(\"{method}\", {arr}, {n}); }})", method=method, arr=arr, n=av2.len()));
        }
        let tv = self.emit_expr(target, ind)?;
        let mut av = vec![tv.clone()];
        for a in args { av.push(self.emit_expr(a, ind)?); }
        let arr = self.tmp();
        self.wl(&format!("{}MoroVal {arr}[{n}] = {{{vals}}};", Self::pad(ind), arr=arr, n=av.len(), vals=av.join(", ")));
        if candidates.len() == 1 && !is_dot {
            let cname = candidates[0].1.clone();
            return Ok(format!("{cname}({n}, {arr})", cname=cname, n=av.len(), arr=arr));
        }
        // runtime dispatch: struct receivers by name, dot receivers fall back to mv_dot_method / place ops
        let disp = self.tmp();
        self.wl(&format!("{}MoroVal {disp} = mv_unit();", Self::pad(ind), disp=disp));
        self.wl(&format!("{}if({arr}[0].tag==MV_STRUCT) {{", Self::pad(ind), arr=arr));
        let mut first = true;
        for (ty, cname) in &candidates {
            let cond = if first { "if" } else { "else if" };
            first = false;
            self.wl(&format!("{}    {cond}(strcmp({arr}[0].as.st->name, \"{ty}\")==0) {{ mv_dec(&{disp}); {disp} = {cname}({n}, {arr}); }}", Self::pad(ind), cond=cond, arr=arr, ty=ty.rsplit("::").next().unwrap_or(ty), disp=disp, cname=cname, n=av.len()));
        }
        if candidates.is_empty() {
            self.wl(&format!("{}    moro_panic(\"method not found\");", Self::pad(ind)));
        } else {
            self.wl(&format!("{}    else {{ moro_panic(\"method not found\"); }}", Self::pad(ind)));
        }
        self.wl(&format!("{}}} else if({arr}[0].tag==MV_ENUM) {{", Self::pad(ind), arr=arr));
        let mut first_e = true;
        for (ty, cname) in &candidates {
            let cond = if first_e { "if" } else { "else if" };
            first_e = false;
            self.wl(&format!("{}    {cond}(strcmp({arr}[0].as.en->name, \"{ty}\")==0) {{ mv_dec(&{disp}); {disp} = {cname}({n}, {arr}); }}", Self::pad(ind), cond=cond, arr=arr, ty=ty.rsplit("::").next().unwrap_or(ty), disp=disp, cname=cname, n=av.len()));
        }
        if candidates.is_empty() {
            self.wl(&format!("{}    moro_panic(\"method not found\");", Self::pad(ind)));
        } else {
            self.wl(&format!("{}    else {{ moro_panic(\"method not found\"); }}", Self::pad(ind)));
        }
        self.wl(&format!("{}}} else {{", Self::pad(ind)));
        if is_dot && method != "push" && method != "pop" {
            self.wl(&format!("{}    g_span_line={line}; g_span_col={col}; mv_dec(&{disp}); {disp} = mv_dot_method(\"{method}\", {arr}, {n});", Self::pad(ind), disp=disp, method=method, arr=arr, n=av.len()));
        } else if is_dot && method == "push" {
            match target {
                Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                    if let Some(ptr) = self.lvalue_ptr(target, ind+1) {
                        self.wl(&format!("{}    mv_dec(&{disp}); {disp} = mv_push({ptr}, {arr}[1]);", Self::pad(ind), disp=disp, ptr=ptr, arr=arr));
                    } else {
                        self.wl(&format!("{}    moro_panic(\"push() method target must be a mutable array place\");", Self::pad(ind)));
                    }
                }
                _ => { self.wl(&format!("{}    moro_panic(\"push() method target must be a mutable array place\");", Self::pad(ind))); }
            }
        } else if is_dot && method == "pop" {
            match target {
                Expr::Ident(_,_,_) | Expr::SelfVal(_,_) | Expr::Field { .. } | Expr::Index { .. } => {
                    if let Some(ptr) = self.lvalue_ptr(target, ind+1) {
                        self.wl(&format!("{}    mv_dec(&{disp}); {disp} = mv_pop({ptr});", Self::pad(ind), disp=disp, ptr=ptr));
                    } else {
                        self.wl(&format!("{}    moro_panic(\"pop() method target must be a mutable array place\");", Self::pad(ind)));
                    }
                }
                _ => { self.wl(&format!("{}    moro_panic(\"pop() method target must be a mutable array place\");", Self::pad(ind))); }
            }
        } else {
            self.wl(&format!("{}    moro_panic(\"method call on non-struct\");", Self::pad(ind)));
        }
        self.wl(&format!("{}}}", Self::pad(ind)));
        Ok(format!("mv_inc({disp})", disp=disp))
    }
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c=='_' { c } else { '_' }).collect()
}
fn module_alias(path: &str) -> String {
    std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("mod").to_string()
}
fn cvar(name: &str) -> String { format!("m_{}", sanitize(name)) }
fn cstr(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c { '\\' => o.push_str("\\\\"), '"' => o.push_str("\\\""), '\n' => o.push_str("\\n"), '\r' => o.push_str("\\r"), '\t' => o.push_str("\\t"), '\0' => o.push_str("\\0"), c if c.is_ascii_graphic() || c==' ' => o.push(c), c => { let mut buf = [0u8; 4]; for b in c.encode_utf8(&mut buf).as_bytes() { use std::fmt::Write; write!(o, "\\{:03o}", b).unwrap(); } } }
    }
    o.push('"'); o
}

const RUNTIME: &str = r##"#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdarg.h>
#include <errno.h>
#include <math.h>

typedef enum { MV_UNIT, MV_I32, MV_I64, MV_BOOL, MV_STRING, MV_ARRAY, MV_STRUCT, MV_OPTION, MV_RESULT, MV_F64, MV_MAP, MV_ENUM, MV_CLOSURE } MVTag;
typedef struct MoroVal MoroVal;
typedef struct MVString MVString;
typedef struct MVArray MVArray;
typedef struct MVMap MVMap;
typedef struct MVField MVField;
typedef struct MVStruct MVStruct;
typedef struct MVOption MVOption;
typedef struct MVResult MVResult;
typedef struct MVEnum MVEnum;
typedef struct MVClosure MVClosure;
typedef MoroVal (*MVFn)(MoroVal*, size_t, MoroVal*, size_t);

struct MoroVal { MVTag tag; union { int32_t i32; int64_t i64; double f64; bool b; MVString* str; MVArray* arr; MVStruct* st; MVOption* opt; MVResult* res; MVMap* map; MVEnum* en; MVClosure* clos; } as; };
struct MVClosure { int rc; MVFn fn; MoroVal* caps; size_t ncaps; };

struct MVString { int rc; size_t len; char* data; };
struct MVArray { int rc; size_t len; size_t cap; MoroVal* items; };
struct MVMapEntry { MoroVal k; MoroVal v; };
struct MVMap { int rc; size_t len; size_t cap; struct MVMapEntry* items; };
struct MVField { char* name; MoroVal val; };
struct MVStruct { int rc; char* name; size_t nfields; MVField* fields; };
struct MVOption { int rc; bool has; MoroVal val; };
struct MVResult { int rc; bool ok; MoroVal val; };
struct MVEnum { int rc; char* name; char* variant; size_t nfields; MoroVal* fields; };

static int moro_argc = 0;
static char** moro_argv = NULL;

static const char* g_span_file = MORO_SRC_FILE;
static int g_span_line = 0;
static int g_span_col = 0;
static void mv_err_prefix(void) { if (g_span_line > 0) fprintf(stderr, "%s:%d:%d: ", g_span_file, g_span_line, g_span_col); }
static void moro_panic(const char* msg) { mv_err_prefix(); fprintf(stderr, "RuntimeError: %s\n", msg); exit(1); }
static void moro_panicf(const char* fmt, ...) { va_list ap; va_start(ap, fmt); mv_err_prefix(); fprintf(stderr, "RuntimeError: "); vfprintf(stderr, fmt, ap); fprintf(stderr, "\n"); va_end(ap); exit(1); }
static void* mv_xmalloc(size_t n) { void* p = malloc(n ? n : 1); if (!p) moro_panic("out of memory"); return p; }
static void* mv_xcalloc(size_t n, size_t sz) { void* p = calloc(n ? n : 1, sz ? sz : 1); if (!p) moro_panic("out of memory"); return p; }
static void* mv_xrealloc(void* ptr, size_t n) { void* p = realloc(ptr, n ? n : 1); if (!p) moro_panic("out of memory"); return p; }
static char* mv_xstrdup(const char* s) { char* p = strdup(s); if (!p) moro_panic("out of memory"); return p; }

static MoroVal mv_unit(void){ MoroVal v; v.tag=MV_UNIT; memset(&v.as,0,sizeof(v.as)); return v; }
static MoroVal mv_i32(int32_t x){ MoroVal v; v.tag=MV_I32; v.as.i32=x; return v; }
static MoroVal mv_i64(int64_t x){ MoroVal v; v.tag=MV_I64; v.as.i64=x; return v; }
static MoroVal mv_to_i64(MoroVal v){ if(v.tag==MV_I32){ v.as.i64=v.as.i32; v.tag=MV_I64; } return v; }
static MoroVal mv_to_i32(MoroVal v){ if(v.tag==MV_I64 && v.as.i64>=-2147483647LL-1 && v.as.i64<=2147483647LL){ v.as.i32=(int32_t)v.as.i64; v.tag=MV_I32; } return v; }
static MoroVal mv_f64(double x){ MoroVal v; v.tag=MV_F64; v.as.f64=x; return v; }
static MoroVal mv_bool(bool x){ MoroVal v; v.tag=MV_BOOL; v.as.b=x; return v; }
static bool mv_as_bool(MoroVal v){ if(v.tag!=MV_BOOL) moro_panic("expected bool"); return v.as.b; }

static void mv_dec(MoroVal* v);
static MVMap* mv_map_raw_new(size_t cap);
static MoroVal mv_inc(MoroVal v);

static MVString* mv_string_new(const char* s, size_t len){
    MVString* p=(MVString*)mv_xmalloc(sizeof(MVString)); p->rc=1; p->len=len; p->data=(char*)mv_xmalloc(len+1); memcpy(p->data,s,len); p->data[len]=0; return p;
}
static MoroVal mv_string(const char* s){ MoroVal v; v.tag=MV_STRING; v.as.str=mv_string_new(s, strlen(s)); return v; }
static MoroVal mv_string_lit(const char* s, size_t len){ MoroVal v; v.tag=MV_STRING; v.as.str=mv_string_new(s, len); return v; }

static MVArray* mv_array_new(size_t cap){
    MVArray* a=(MVArray*)mv_xmalloc(sizeof(MVArray)); a->rc=1; a->len=0; a->cap=cap<4?4:cap; a->items=(MoroVal*)mv_xcalloc(a->cap,sizeof(MoroVal)); return a;
}
static MoroVal mv_array_empty(void){ MoroVal v; v.tag=MV_ARRAY; v.as.arr=mv_array_new(4); return v; }
static void mv_coerce_skip(const char* s, int* pos){
    char c=s[(*pos)++];
    if(c=='['){ mv_coerce_skip(s,pos); (*pos)++; }
    else if(c=='O'){ mv_coerce_skip(s,pos); }
    else if(c=='R' || c=='M'){ mv_coerce_skip(s,pos); (*pos)++; mv_coerce_skip(s,pos); }
}
static MoroVal mv_coerce_specw(MoroVal v, const char* s, int* pos, int* owned){
    *owned=0;
    char c=s[(*pos)++];
    if(c=='i'){ if(v.tag==MV_I64 && v.as.i64>=-2147483647LL-1 && v.as.i64<=2147483647LL){ v.as.i32=(int32_t)v.as.i64; v.tag=MV_I32; } return v; }
    if(c=='l'){ if(v.tag==MV_I32){ v.as.i64=v.as.i32; v.tag=MV_I64; } return v; }
    if(c=='f'){ if(v.tag==MV_I32){ v.as.f64=(double)v.as.i32; v.tag=MV_F64; } else if(v.tag==MV_I64){ v.as.f64=(double)v.as.i64; v.tag=MV_F64; } return v; }
    if(c=='_') return v;
    if(c=='['){
        if(v.tag==MV_ARRAY){ int _sv=*pos; MoroVal r; r.tag=MV_ARRAY; r.as.arr=mv_array_new(v.as.arr->len); for(size_t i=0;i<v.as.arr->len;i++){ int _o; MoroVal _c=mv_coerce_specw(v.as.arr->items[i], s, pos, &_o); *pos=_sv; r.as.arr->items[i]=_o?_c:mv_inc(_c); } *pos=_sv; mv_coerce_skip(s,pos); (*pos)++; r.as.arr->len=v.as.arr->len; *owned=1; return r; }
        mv_coerce_skip(s,pos); (*pos)++; return v;
    }
    if(c=='O'){
        if(v.tag==MV_OPTION){ MoroVal r; r.tag=MV_OPTION; r.as.opt=(MVOption*)mv_xmalloc(sizeof(MVOption)); r.as.opt->rc=1; r.as.opt->has=v.as.opt->has; { int _o; MoroVal _c=mv_coerce_specw(v.as.opt->val, s, pos, &_o); r.as.opt->val=_o?_c:mv_inc(_c); } *owned=1; return r; }
        mv_coerce_skip(s,pos); return v;
    }
    if(c=='R'){
        if(v.tag==MV_RESULT){ MoroVal r; r.tag=MV_RESULT; r.as.res=(MVResult*)mv_xmalloc(sizeof(MVResult)); r.as.res->rc=1; r.as.res->ok=v.as.res->ok; if(v.as.res->ok){ int _o; MoroVal _c=mv_coerce_specw(v.as.res->val, s, pos, &_o); (*pos)++; mv_coerce_skip(s,pos); r.as.res->val=_o?_c:mv_inc(_c); } else { mv_coerce_skip(s,pos); (*pos)++; int _o; MoroVal _c=mv_coerce_specw(v.as.res->val, s, pos, &_o); r.as.res->val=_o?_c:mv_inc(_c); } *owned=1; return r; }
        mv_coerce_skip(s,pos); (*pos)++; mv_coerce_skip(s,pos); return v;
    }
    if(c=='M'){
        if(v.tag==MV_MAP){ int _sv=*pos; MoroVal r; r.tag=MV_MAP; MVMap* mm=mv_map_raw_new(v.as.map->len); r.as.map=mm; for(size_t i=0;i<v.as.map->len;i++){ *pos=_sv; int _o; MoroVal _ck=mv_coerce_specw(v.as.map->items[i].k, s, pos, &_o); (*pos)++; int _o2; MoroVal _cv=mv_coerce_specw(v.as.map->items[i].v, s, pos, &_o2); mm->items[mm->len].k=_o?_ck:mv_inc(_ck); mm->items[mm->len].v=_o2?_cv:mv_inc(_cv); mm->len++; } *pos=_sv; mv_coerce_skip(s,pos); (*pos)++; mv_coerce_skip(s,pos); *owned=1; return r; }
        mv_coerce_skip(s,pos); (*pos)++; mv_coerce_skip(s,pos); return v;
    }
    return v;
}
static MoroVal mv_coerce_spec(MoroVal v, const char* s){ int _p=0,_o; return mv_coerce_specw(v, s, &_p, &_o); }

static MVMap* mv_map_raw_new(size_t cap){ MVMap* m=(MVMap*)mv_xmalloc(sizeof(MVMap)); m->rc=1; m->len=0; m->cap=cap<4?4:cap; m->items=(struct MVMapEntry*)mv_xcalloc(m->cap,sizeof(struct MVMapEntry)); return m; }
static MoroVal mv_map_create(void){ MoroVal v; v.tag=MV_MAP; v.as.map=mv_map_raw_new(4); return v; }

static MoroVal mv_struct_new(const char* name, size_t nfields){
    MVStruct* s=(MVStruct*)mv_xmalloc(sizeof(MVStruct)); s->rc=1; s->name=mv_xstrdup(name); s->nfields=nfields; s->fields=(MVField*)mv_xcalloc(nfields,sizeof(MVField)); for(size_t i=0;i<nfields;i++){s->fields[i].name=NULL; s->fields[i].val=mv_unit();}
    MoroVal v; v.tag=MV_STRUCT; v.as.st=s; return v;
}
static void mv_struct_set(MoroVal* obj, size_t idx, const char* name, MoroVal val){
    if(obj->tag!=MV_STRUCT) moro_panic("struct set on non-struct");
    obj->as.st->fields[idx].name=mv_xstrdup(name);
    mv_dec(&obj->as.st->fields[idx].val);
    obj->as.st->fields[idx].val=val;
}
static int mv_enum_name_eq(const char* a, const char* b){
    size_t la=strlen(a), lb=strlen(b);
    if(la==lb) return strcmp(a,b)==0;
    if(la>=lb+2) return a[la-lb-2]==':' && a[la-lb-1]==':' && strcmp(a+la-lb,b)==0;
    if(lb>=la+2) return b[lb-la-2]==':' && b[lb-la-1]==':' && strcmp(b+lb-la,a)==0;
    return 0;
}
static MoroVal mv_enum_new(const char* name, const char* variant, size_t nfields){
    MVEnum* e=(MVEnum*)mv_xmalloc(sizeof(MVEnum)); e->rc=1; e->name=mv_xstrdup(name); e->variant=mv_xstrdup(variant); e->nfields=nfields; e->fields=(MoroVal*)mv_xcalloc(nfields,sizeof(MoroVal)); for(size_t i=0;i<nfields;i++) e->fields[i]=mv_unit();
    MoroVal v; v.tag=MV_ENUM; v.as.en=e; return v;
}
static void mv_enum_set(MoroVal* obj, size_t idx, MoroVal val){
    if(obj->tag!=MV_ENUM) moro_panic("enum set on non-enum");
    mv_dec(&obj->as.en->fields[idx]);
    obj->as.en->fields[idx]=val;
}
static MoroVal mv_enum_get(MoroVal v, size_t idx){
    if(v.tag!=MV_ENUM) moro_panic("enum field access on non-enum value");
    if(idx>=v.as.en->nfields) moro_panicf("enum field index %zu out of bounds", idx);
    return mv_inc(v.as.en->fields[idx]);
}

static MoroVal mv_option_some(MoroVal inner){ MVOption* o=(MVOption*)mv_xmalloc(sizeof(MVOption)); o->rc=1; o->has=true; o->val=inner; MoroVal v; v.tag=MV_OPTION; v.as.opt=o; return v; }
static MoroVal mv_option_none(void){ MVOption* o=(MVOption*)mv_xmalloc(sizeof(MVOption)); o->rc=1; o->has=false; o->val=mv_unit(); MoroVal v; v.tag=MV_OPTION; v.as.opt=o; return v; }
static MoroVal mv_result_ok(MoroVal inner){ MVResult* r=(MVResult*)mv_xmalloc(sizeof(MVResult)); r->rc=1; r->ok=true; r->val=inner; MoroVal v; v.tag=MV_RESULT; v.as.res=r; return v; }
static MoroVal mv_result_err(MoroVal inner){ MVResult* r=(MVResult*)mv_xmalloc(sizeof(MVResult)); r->rc=1; r->ok=false; r->val=inner; MoroVal v; v.tag=MV_RESULT; v.as.res=r; return v; }

static MoroVal mv_inc(MoroVal v){
    switch(v.tag){
        case MV_STRING: if(v.as.str) v.as.str->rc++; break;
        case MV_ARRAY: if(v.as.arr) v.as.arr->rc++; break;
        case MV_MAP: if(v.as.map) v.as.map->rc++; break;
        case MV_STRUCT: if(v.as.st) v.as.st->rc++; break;
        case MV_ENUM: if(v.as.en) v.as.en->rc++; break;
        case MV_OPTION: if(v.as.opt) v.as.opt->rc++; break;
        case MV_RESULT: if(v.as.res) v.as.res->rc++; break;
        case MV_CLOSURE: if(v.as.clos) v.as.clos->rc++; break;
        default: break;
    }
    return v;
}

static void mv_dec(MoroVal* v){
    if(!v) return;
    switch(v->tag){
        case MV_STRING:
            if(v->as.str && --v->as.str->rc==0){ free(v->as.str->data); free(v->as.str); }
            v->as.str=NULL; break;
        case MV_ARRAY:
            if(v->as.arr && --v->as.arr->rc==0){ for(size_t i=0;i<v->as.arr->len;i++) mv_dec(&v->as.arr->items[i]); free(v->as.arr->items); free(v->as.arr); }
            v->as.arr=NULL; break;
        case MV_MAP:
            if(v->as.map && --v->as.map->rc==0){ for(size_t i=0;i<v->as.map->len;i++){ mv_dec(&v->as.map->items[i].k); mv_dec(&v->as.map->items[i].v); } free(v->as.map->items); free(v->as.map); }
            v->as.map=NULL; break;
        case MV_STRUCT:
            if(v->as.st && --v->as.st->rc==0){ for(size_t i=0;i<v->as.st->nfields;i++){ free(v->as.st->fields[i].name); mv_dec(&v->as.st->fields[i].val);} free(v->as.st->fields); free(v->as.st->name); free(v->as.st); }
            v->as.st=NULL; break;
        case MV_OPTION:
            if(v->as.opt && --v->as.opt->rc==0){ mv_dec(&v->as.opt->val); free(v->as.opt); }
            v->as.opt=NULL; break;
        case MV_RESULT:
            if(v->as.res && --v->as.res->rc==0){ mv_dec(&v->as.res->val); free(v->as.res); }
            v->as.res=NULL; break;
        case MV_ENUM:
            if(v->as.en && --v->as.en->rc==0){ for(size_t i=0;i<v->as.en->nfields;i++) mv_dec(&v->as.en->fields[i]); free(v->as.en->fields); free(v->as.en->name); free(v->as.en->variant); free(v->as.en); }
            v->as.en=NULL; break;
                case MV_CLOSURE:
            if(v->as.clos && --v->as.clos->rc==0){ for(size_t i=0;i<v->as.clos->ncaps;i++) mv_dec(&v->as.clos->caps[i]); free(v->as.clos->caps); free(v->as.clos); }
            v->as.clos=NULL; break;
default: break;
    }
    v->tag=MV_UNIT;
}

static MoroVal mv_clone(MoroVal v);
static MoroVal mv_closure_new(MVFn fn, MoroVal* caps, size_t ncaps){ MVClosure* c=(MVClosure*)mv_xmalloc(sizeof(MVClosure)); c->rc=1; c->fn=fn; c->ncaps=ncaps; c->caps=NULL; if(ncaps>0){ c->caps=(MoroVal*)mv_xmalloc(ncaps*sizeof(MoroVal)); for(size_t i=0;i<ncaps;i++) c->caps[i]=mv_clone(caps[i]); } MoroVal v; v.tag=MV_CLOSURE; v.as.clos=c; return v; }
static MoroVal mv_call_closure(MoroVal cl, MoroVal* args, size_t nargs){ if(cl.tag!=MV_CLOSURE || !cl.as.clos || !cl.as.clos->fn) moro_panic("cannot call non-function value"); return cl.as.clos->fn(cl.as.clos->caps, cl.as.clos->ncaps, args, nargs); }
static MoroVal mv_clone(MoroVal v){
    switch(v.tag){
        case MV_UNIT: return mv_unit();
        case MV_I32: return mv_i32(v.as.i32);
        case MV_I64: return mv_i64(v.as.i64);
        case MV_F64: return mv_f64(v.as.f64);
        case MV_BOOL: return mv_bool(v.as.b);
        case MV_STRING: return v.as.str ? mv_string_lit(v.as.str->data, v.as.str->len) : mv_string("");
        case MV_ARRAY: {
            MoroVal a = mv_array_empty();
            for(size_t i=0;i<v.as.arr->len;i++){
                MVArray* arr=a.as.arr; if(arr->len==arr->cap){arr->cap*=2; arr->items=(MoroVal*)mv_xrealloc(arr->items, arr->cap*sizeof(MoroVal));}
                arr->items[arr->len++]=mv_clone(v.as.arr->items[i]);
            }
            return a;
        }
        case MV_MAP: {
            MoroVal r = mv_map_create();
            for(size_t i=0;i<v.as.map->len;i++){
                MVMap* mm=r.as.map; if(mm->len==mm->cap){mm->cap*=2; mm->items=(struct MVMapEntry*)mv_xrealloc(mm->items, mm->cap*sizeof(struct MVMapEntry));}
                mm->items[mm->len].k=mv_clone(v.as.map->items[i].k);
                mm->items[mm->len].v=mv_clone(v.as.map->items[i].v);
                mm->len++;
            }
            return r;
        }
        case MV_STRUCT: {
            MoroVal s = mv_struct_new(v.as.st->name, v.as.st->nfields);
            for(size_t i=0;i<v.as.st->nfields;i++) mv_struct_set(&s, i, v.as.st->fields[i].name, mv_clone(v.as.st->fields[i].val));
            return s;
        }
        case MV_ENUM: {
            MoroVal e = mv_enum_new(v.as.en->name, v.as.en->variant, v.as.en->nfields);
            for(size_t i=0;i<v.as.en->nfields;i++) mv_enum_set(&e, i, mv_clone(v.as.en->fields[i]));
            return e;
        }
        case MV_OPTION:
            if(v.as.opt->has) return mv_option_some(mv_clone(v.as.opt->val));
            return mv_option_none();
        case MV_RESULT:
            if(v.as.res->ok) return mv_result_ok(mv_clone(v.as.res->val));
            return mv_result_err(mv_clone(v.as.res->val));
        case MV_CLOSURE: {
            if(!v.as.clos) return mv_unit();
            MoroVal* cc=NULL;
            if(v.as.clos->ncaps>0){ cc=(MoroVal*)mv_xmalloc(v.as.clos->ncaps*sizeof(MoroVal)); for(size_t i=0;i<v.as.clos->ncaps;i++) cc[i]=mv_clone(v.as.clos->caps[i]); }
            { MVClosure* cl=(MVClosure*)mv_xmalloc(sizeof(MVClosure)); cl->rc=1; cl->fn=v.as.clos->fn; cl->ncaps=v.as.clos->ncaps; cl->caps=cc; MoroVal r; r.tag=MV_CLOSURE; r.as.clos=cl; return r; }
        }
    }
    return mv_unit();
}

static void mv_format_f64(double x, char* buf, size_t cap){
    if(isnan(x)){ snprintf(buf,cap,"NaN"); return; }
    if(isinf(x)){ snprintf(buf,cap, x<0?"-inf":"inf"); return; }
    if(x==0.0){ snprintf(buf,cap, signbit(x)?"-0":"0"); return; }
    char tmp[64];
    for(int pr=1;pr<=17;pr++){
        snprintf(tmp,sizeof(tmp),"%.*g",pr,x);
        if(strtod(tmp,NULL)==x) break;
    }
    const char* e=strchr(tmp,'e');
    if(!e) e=strchr(tmp,'E');
    if(!e){ snprintf(buf,cap,"%s",tmp); return; }
    char mant[64]; size_t ml=(size_t)(e-tmp); memcpy(mant,tmp,ml); mant[ml]=0;
    int expv=atoi(e+1);
    char digits[64]; int di=0; int dotpos=-1;
    for(size_t i=0;mant[i];i++){ if(mant[i]=='.') dotpos=di; else if(mant[i]!='-') digits[di++]=mant[i]; }
    digits[di]=0;
    int point = (dotpos<0) ? di+expv : dotpos+expv;
    char* o=buf; char* end=buf+cap-1;
    if(tmp[0]=='-'){ if(o<end) *o++='-'; }
    if(point<=0){
        if(o<end) *o++='0'; if(o<end) *o++='.';
        for(int i=0;i<-point && o<end;i++) *o++='0';
        for(int i=0;i<di && o<end;i++) *o++=digits[i];
    } else if(point>=di){
        for(int i=0;i<di && o<end;i++) *o++=digits[i];
        for(int i=di;i<point && o<end;i++) *o++='0';
    } else {
        for(int i=0;i<point && o<end;i++) *o++=digits[i];
        if(o<end) *o++='.';
        for(int i=point;i<di && o<end;i++) *o++=digits[i];
    }
    *o=0;
}
static void mv_fprint_val(FILE* out, MoroVal v){
    switch(v.tag){
        case MV_UNIT: fprintf(out, "()"); break;
        case MV_I32: fprintf(out, "%d", v.as.i32); break;
        case MV_I64: fprintf(out, "%lld", (long long)v.as.i64); break;
        case MV_F64: { char buf[400]; mv_format_f64(v.as.f64, buf, sizeof(buf)); fprintf(out, "%s", buf); } break;
        case MV_BOOL: fprintf(out, "%s", v.as.b?"true":"false"); break;
        case MV_STRING: if(v.as.str) fwrite(v.as.str->data, 1, v.as.str->len, out); break;
        case MV_ARRAY:
            fprintf(out, "["); for(size_t i=0;i<v.as.arr->len;i++){ if(i) fprintf(out, ", "); mv_fprint_val(out, v.as.arr->items[i]); } fprintf(out, "]"); break;
        case MV_MAP:
            fprintf(out, "{"); for(size_t i=0;i<v.as.map->len;i++){ if(i) fprintf(out, ", "); mv_fprint_val(out, v.as.map->items[i].k); fprintf(out, ": "); mv_fprint_val(out, v.as.map->items[i].v); } fprintf(out, "}"); break;
        case MV_STRUCT:
            fprintf(out, "%s { ", v.as.st->name); for(size_t i=0;i<v.as.st->nfields;i++){ if(i) fprintf(out, ", "); fprintf(out, "%s: ", v.as.st->fields[i].name); mv_fprint_val(out, v.as.st->fields[i].val);} fprintf(out, " }"); break;
        case MV_ENUM:
            fprintf(out, "%s", v.as.en->variant); if(v.as.en->nfields){ fprintf(out, "("); for(size_t i=0;i<v.as.en->nfields;i++){ if(i) fprintf(out, ", "); mv_fprint_val(out, v.as.en->fields[i]); } fprintf(out, ")"); } break;
        case MV_OPTION:
            if(v.as.opt->has){ fprintf(out, "Some("); mv_fprint_val(out, v.as.opt->val); fprintf(out, ")"); } else fprintf(out, "None"); break;
        case MV_RESULT:
            if(v.as.res->ok){ fprintf(out, "Ok("); mv_fprint_val(out, v.as.res->val); fprintf(out, ")"); } else { fprintf(out, "Err("); mv_fprint_val(out, v.as.res->val); fprintf(out, ")"); } break;
        case MV_CLOSURE: fprintf(out, "<fn>"); break;
    }
}
static void mv_print(int n, ...){
    va_list ap; va_start(ap,n);
    for(int i=0;i<n;i++){ MoroVal v = va_arg(ap,MoroVal); mv_fprint_val(stdout, v); if(i+1<n) printf(" "); }
    printf("\n"); va_end(ap);
}

static int64_t mv_utf8_len(const char* s);
static int64_t mv_utf8_len_n(const char* s, size_t len);
static size_t mv_utf8_char_span(const char* s, long long char_idx, size_t* out_len){
    const unsigned char* p=(const unsigned char*)s;
    long long cur=0;
    while(*p){
        unsigned char c=*p;
        size_t clen = (c<0x80)?1:((c&0xE0)==0xC0)?2:((c&0xF0)==0xE0)?3:4;
        if(cur==char_idx){ *out_len=clen; return (size_t)(p-(const unsigned char*)s); }
        p+=clen; cur++;
    }
    *out_len=0; return (size_t)(p-(const unsigned char*)s);
}
static size_t mv_utf8_char_span_n(const char* s, size_t len, long long char_idx, size_t* out_len){
    size_t k=0; long long cur=0;
    while(k<len){
        unsigned char c=(unsigned char)s[k];
        size_t clen = (c<0x80)?1:((c&0xE0)==0xC0)?2:((c&0xF0)==0xE0)?3:4;
        if(k+clen>len) clen=len-k;
        if(cur==char_idx){ *out_len=clen; return k; }
        k+=clen; cur++;
    }
    *out_len=0; return k;
}
static MoroVal mv_index(MoroVal target, MoroVal idxv){
    if(idxv.tag!=MV_I32 && idxv.tag!=MV_I64) moro_panic("index must be integer");
    long long idx = idxv.tag==MV_I32 ? idxv.as.i32 : idxv.as.i64;
    long long orig = idx;
    if(target.tag==MV_ARRAY){
        if(idx<0) idx = (long long)target.as.arr->len + idx;
        if(idx<0 || (size_t)idx>=target.as.arr->len) moro_panicf("index out of bounds: %lld for len %zu", orig, target.as.arr->len);
        return mv_inc(target.as.arr->items[idx]);
    }
    if(target.tag==MV_STRING){
        const char* data = target.as.str ? target.as.str->data : "";
        long long total = target.as.str ? mv_utf8_len_n(data, target.as.str->len) : 0;
        long long ci = idx<0 ? total+idx : idx;
        if(ci<0 || ci>=total) moro_panicf("index out of bounds: %lld for len %lld", orig, total);
        size_t clen=0; size_t off = mv_utf8_char_span_n(data, target.as.str ? target.as.str->len : 0, ci, &clen);
        MoroVal r; r.tag=MV_STRING; r.as.str=mv_string_new(data+off, clen); return r;
    }
    moro_panic("cannot index into non-array");
    return mv_unit();
}
static void mv_index_assign(MoroVal* target, MoroVal idxv, MoroVal val){
    if(idxv.tag!=MV_I32 && idxv.tag!=MV_I64) moro_panic("index must be integer");
    long long idx = idxv.tag==MV_I32 ? idxv.as.i32 : idxv.as.i64;
    if(target->tag==MV_STRING){ mv_dec(&val); moro_panic("cannot assign to an index of a string: strings are immutable"); }
    if(target->tag!=MV_ARRAY) moro_panic("cannot index into non-array");
    long long orig = idx;
    if(idx<0) idx = (long long)target->as.arr->len + idx;
    if(idx<0 || (size_t)idx>=target->as.arr->len) moro_panicf("index out of bounds: %lld for len %zu", orig, target->as.arr->len);
    mv_dec(&target->as.arr->items[idx]);
    target->as.arr->items[idx]=val;
}
static MoroVal* mv_index_ptr(MoroVal* target, MoroVal idxv){
    if(idxv.tag!=MV_I32 && idxv.tag!=MV_I64){ mv_dec(&idxv); moro_panic("index must be integer"); }
    long long idx = idxv.tag==MV_I32 ? idxv.as.i32 : idxv.as.i64;
    if(target->tag==MV_STRING){ mv_dec(&idxv); moro_panic("cannot assign to an index of a string: strings are immutable"); }
    if(target->tag!=MV_ARRAY){ mv_dec(&idxv); moro_panic("cannot index into non-array"); }
    long long orig = idx;
    if(idx<0) idx = (long long)target->as.arr->len + idx;
    if(idx<0 || (size_t)idx>=target->as.arr->len){ mv_dec(&idxv); moro_panicf("index out of bounds: %lld for len %zu", orig, target->as.arr->len); }
    mv_dec(&idxv);
    return &target->as.arr->items[idx];
}
static MoroVal mv_field(MoroVal obj, const char* field){
    if(obj.tag!=MV_STRUCT) moro_panic("cannot access field on non-struct");
    for(size_t i=0;i<obj.as.st->nfields;i++) if(strcmp(obj.as.st->fields[i].name, field)==0) return mv_inc(obj.as.st->fields[i].val);
    moro_panicf("struct '%s' has no field '%s'", obj.as.st->name, field);
    return mv_unit();
}
static MoroVal* mv_field_ptr(MoroVal* obj, const char* field){
    if(obj->tag!=MV_STRUCT) moro_panic("cannot access field on non-struct");
    for(size_t i=0;i<obj->as.st->nfields;i++) if(strcmp(obj->as.st->fields[i].name, field)==0) return &obj->as.st->fields[i].val;
    moro_panicf("struct '%s' has no field '%s'", obj->as.st->name, field);
    return NULL;
}
static void mv_field_assign(MoroVal* obj, const char* field, MoroVal val){
    if(obj->tag!=MV_STRUCT) moro_panic("cannot access field on non-struct");
    for(size_t i=0;i<obj->as.st->nfields;i++) if(strcmp(obj->as.st->fields[i].name, field)==0){ mv_dec(&obj->as.st->fields[i].val); obj->as.st->fields[i].val=val; return; }
    moro_panicf("struct '%s' has no field '%s'", obj->as.st->name, field);
}
static void mv_field_index_assign(MoroVal* obj, const char* field, MoroVal idxv, MoroVal val){
    if(obj->tag!=MV_STRUCT){ mv_dec(&idxv); mv_dec(&val); moro_panic("cannot access field on non-struct"); }
    for(size_t i=0;i<obj->as.st->nfields;i++) if(strcmp(obj->as.st->fields[i].name, field)==0){
        mv_index_assign(&obj->as.st->fields[i].val, idxv, val);
        mv_dec(&idxv);
        return;
    }
    mv_dec(&idxv); mv_dec(&val);
    moro_panicf("struct '%s' has no field '%s'", obj->as.st->name, field);
}
static int64_t mv_utf8_len(const char* s){
    int64_t n=0; for(const unsigned char* p=(const unsigned char*)s; *p; ++p){ if((*p & 0xC0) != 0x80) n++; } return n;
}
static int64_t mv_utf8_len_n(const char* s, size_t len){ int64_t n=0; for(size_t k=0;k<len;k++){ unsigned char c=(unsigned char)s[k]; if((c & 0xC0) != 0x80) n++; } return n; }
static MoroVal mv_len(MoroVal v){
    if(v.tag==MV_ARRAY) return mv_i64((int64_t)v.as.arr->len);
    if(v.tag==MV_MAP) return mv_i64((int64_t)v.as.map->len);
    if(v.tag==MV_STRING) return mv_i64(mv_utf8_len_n(v.as.str->data, v.as.str->len));
    moro_panic("len() expects array or string");
    return mv_unit();
}
static MoroVal mv_push(MoroVal* arr, MoroVal val){
    if(arr->tag!=MV_ARRAY) moro_panic("push() expects array");
    MVArray* a=arr->as.arr;
    if(a->len==a->cap){ a->cap*=2; a->items=(MoroVal*)mv_xrealloc(a->items,a->cap*sizeof(MoroVal)); }
    a->items[a->len++]=val;
    return mv_unit();
}
static MoroVal mv_pop(MoroVal* arr){
    if(arr->tag!=MV_ARRAY) moro_panic("pop() expects array");
    MVArray* a=arr->as.arr;
    if(a->len==0) return mv_option_none();
    a->len--; MoroVal v=a->items[a->len]; a->items[a->len]=mv_unit();
    return mv_option_some(v);
}
static MoroVal mv_field_push(MoroVal* obj, const char* field, MoroVal val){
    if(obj->tag!=MV_STRUCT){ mv_dec(&val); moro_panic("cannot access field on non-struct"); }
    for(size_t i=0;i<obj->as.st->nfields;i++) if(strcmp(obj->as.st->fields[i].name, field)==0){
        return mv_push(&obj->as.st->fields[i].val, val);
    }
    mv_dec(&val);
    moro_panicf("struct '%s' has no field '%s'", obj->as.st->name, field);
    return mv_unit();
}
static MoroVal mv_field_pop(MoroVal* obj, const char* field){
    if(obj->tag!=MV_STRUCT) moro_panic("cannot access field on non-struct");
    for(size_t i=0;i<obj->as.st->nfields;i++) if(strcmp(obj->as.st->fields[i].name, field)==0){
        return mv_pop(&obj->as.st->fields[i].val);
    }
    moro_panicf("struct '%s' has no field '%s'", obj->as.st->name, field);
    return mv_option_none();
}
static int mv_valid_utf8(const char* s, size_t n){
    size_t i=0;
    while(i<n){
        unsigned char c=(unsigned char)s[i]; size_t need; unsigned int cp;
        if(c<0x80){ i++; continue; }
        else if((c&0xE0)==0xC0){ need=1; cp=c&0x1F; if(cp<2) return 0; }
        else if((c&0xF0)==0xE0){ need=2; cp=c&0x0F; }
        else if((c&0xF8)==0xF0){ need=3; cp=c&0x07; }
        else return 0;
        if(i+need>=n) return 0;
        for(size_t j=1;j<=need;j++){ unsigned char cc=(unsigned char)s[i+j]; if((cc&0xC0)!=0x80) return 0; cp=(cp<<6)|(cc&0x3F); }
        if(need==2 && cp<0x800) return 0;
        if(need==3 && (cp<0x10000 || cp>0x10FFFF)) return 0;
        if(cp>=0xD800 && cp<=0xDFFF) return 0;
        i+=need+1;
    }
    return 1;
}
static MoroVal mv_read_file(MoroVal pathv){
    if(pathv.tag!=MV_STRING) moro_panic("read_file() path must be string");
    const char* path = pathv.as.str ? pathv.as.str->data : "";
    FILE* f = fopen(path, "rb");
    if(!f){ return mv_result_err(mv_string("cannot open file")); }
    fseek(f, 0, SEEK_END);
    long sz = ftell(f);
    if(sz < 0){ fclose(f); return mv_result_err(mv_string("cannot read file")); }
    fseek(f, 0, SEEK_SET);
    char* buf = (char*)mv_xmalloc((size_t)sz + 1);
    if(!buf){ fclose(f); return mv_result_err(mv_string("out of memory")); }
    size_t n = fread(buf, 1, (size_t)sz, f);
    fclose(f);
    if(!mv_valid_utf8(buf, n)){ free(buf); return mv_result_err(mv_string("stream did not contain valid UTF-8")); }
    buf[n] = '\0';
    MoroVal s = mv_string_lit(buf, n);
    free(buf);
    return mv_result_ok(s);
}
static MoroVal mv_write_file(MoroVal pathv, MoroVal contentv){
    if(pathv.tag!=MV_STRING) moro_panic("write_file() path must be string");
    if(contentv.tag!=MV_STRING) moro_panic("write_file() content must be string");
    const char* path = pathv.as.str ? pathv.as.str->data : "";
    const char* content = contentv.as.str ? contentv.as.str->data : "";
    FILE* f = fopen(path, "wb");
    if(!f){ return mv_result_err(mv_string("cannot open file for writing")); }
    size_t len = contentv.as.str ? contentv.as.str->len : 0;
    size_t n = fwrite(content, 1, len, f);
    if(n != len){ fclose(f); return mv_result_err(mv_string("cannot open file for writing")); }
    fclose(f);
    return mv_result_ok(mv_bool(true));
}
static MoroVal mv_file_exists(MoroVal pathv){
    if(pathv.tag!=MV_STRING) moro_panic("file_exists() path must be string");
    const char* path = pathv.as.str ? pathv.as.str->data : "";
    FILE* f = fopen(path, "rb");
    if(f){ fclose(f); return mv_bool(true); }
    return mv_bool(false);
}
static MoroVal mv_args(void){
    MoroVal arr = mv_array_empty();
    int start = moro_argc;
    for(int i=0; i<moro_argc; i++){ if(moro_argv[i] && strcmp(moro_argv[i], "--")==0){ start = i+1; break; } }
    for(int i=start; i<moro_argc; i++){
        MoroVal s = mv_string(moro_argv[i] ? moro_argv[i] : "");
        mv_push(&arr, s);
    }
    return arr;
}
static MoroVal mv_env_get(MoroVal namev){
    if(namev.tag!=MV_STRING) moro_panic("env_get() name must be string");
    const char* name = namev.as.str ? namev.as.str->data : "";
    const char* val = getenv(name);
    if(!val) return mv_option_none();
    return mv_option_some(mv_string(val));
}
static MoroVal mv_read_line(void){
    char buf[4096];
    size_t n=0; int c; int any=0;
    while((c=fgetc(stdin))!=EOF){ any=1; if(n<sizeof(buf)-1) buf[n++]=(char)c; if(c=='\n') break; }
    if(!any){
        if(feof(stdin)) return mv_result_err(mv_string("EOF"));
        return mv_result_err(mv_string("read_line failed"));
    }
    while(n>0 && (buf[n-1]=='\n' || buf[n-1]=='\r')) buf[--n]=0;
    return mv_result_ok(mv_string_lit(buf, n));
}
static MoroVal mv_exit(MoroVal codev){
    int code = 0;
    if(codev.tag==MV_I32) code = codev.as.i32;
    else if(codev.tag==MV_I64) code = (int)codev.as.i64;
    else moro_panic("exit() code must be i32/i64");
    exit(code);
    return mv_unit();
}
static MoroVal mv_panic_msg(MoroVal msg){
    if(msg.tag==MV_STRING && msg.as.str) {
        mv_err_prefix(); fprintf(stderr, "RuntimeError: ");
        fwrite(msg.as.str->data,1,msg.as.str->len,stderr); fputc('\n',stderr);
        mv_dec(&msg);
        exit(1);
    }
    mv_dec(&msg);
    moro_panic("panic() message must be string");
    return mv_unit();
}
static MoroVal mv_assert(MoroVal cond, MoroVal msg){
    if(cond.tag!=MV_BOOL){ mv_dec(&cond); mv_dec(&msg); moro_panic("assert() condition must be bool"); }
    if(!cond.as.b){
        if(msg.tag==MV_STRING && msg.as.str) {
            mv_err_prefix(); fprintf(stderr, "RuntimeError: ");
            fwrite(msg.as.str->data,1,msg.as.str->len,stderr); fputc('\n',stderr);
            mv_dec(&cond); mv_dec(&msg);
            exit(1);
        }
        mv_dec(&cond); mv_dec(&msg);
        moro_panic("assertion failed");
    }
    mv_dec(&cond); mv_dec(&msg);
    return mv_unit();
}
static MoroVal mv_contains(MoroVal s, MoroVal sub){
    if(s.tag!=MV_STRING || sub.tag!=MV_STRING) moro_panic("contains() expects (string,string)");
    { size_t sl=s.as.str->len, pl=sub.as.str->len;
      if(pl==0) return mv_bool(true);
      if(pl>sl) return mv_bool(false);
      for(size_t i=0;i+pl<=sl;i++) if(memcmp(s.as.str->data+i, sub.as.str->data, pl)==0) return mv_bool(true);
      return mv_bool(false); }
}
static MoroVal mv_starts_with(MoroVal s, MoroVal pre){
    if(s.tag!=MV_STRING || pre.tag!=MV_STRING) moro_panic("starts_with() expects (string,string)");
    size_t sl=s.as.str->len, pl=pre.as.str->len;
    if(pl>sl) return mv_bool(false);
    return mv_bool(strncmp(s.as.str->data, pre.as.str->data, pl)==0);
}
static MoroVal mv_ends_with(MoroVal s, MoroVal suf){
    if(s.tag!=MV_STRING || suf.tag!=MV_STRING) moro_panic("ends_with() expects (string,string)");
    size_t sl=s.as.str->len, pl=suf.as.str->len;
    if(pl>sl) return mv_bool(false);
    return mv_bool(memcmp(s.as.str->data + (sl-pl), suf.as.str->data, pl)==0);
}
static int mv_is_space_cp(unsigned int cp){
    return cp==' '||(cp>=0x09&&cp<=0x0D)||cp==0x85||cp==0xA0||cp==0x1680||(cp>=0x2000&&cp<=0x200A)||cp==0x2028||cp==0x2029||cp==0x202F||cp==0x205F||cp==0x3000;
}
static size_t mv_utf8_decode_cp(const char* s, size_t n, unsigned int* cp){
    if(n==0){ *cp=0; return 0; }
    unsigned char c=(unsigned char)s[0];
    if(c<0x80){ *cp=c; return 1; }
    size_t need; unsigned int v;
    if((c&0xE0)==0xC0){ need=2; v=c&0x1F; }
    else if((c&0xF0)==0xE0){ need=3; v=c&0x0F; }
    else if((c&0xF8)==0xF0){ need=4; v=c&0x07; }
    else { *cp=0xFFFD; return 1; }
    if(n<need){ *cp=0xFFFD; return 1; }
    for(size_t j=1;j<need;j++){ unsigned char cc=(unsigned char)s[j]; if((cc&0xC0)!=0x80){ *cp=0xFFFD; return 1; } v=(v<<6)|(cc&0x3F); }
    *cp=v; return need;
}
static MoroVal mv_trim(MoroVal s){
    if(s.tag!=MV_STRING) moro_panic("trim() expects string");
    const char* data = s.as.str->data;
    size_t len = s.as.str->len;
    size_t start = 0;
    while(start < len){ unsigned int cp; size_t b=mv_utf8_decode_cp(data+start, len-start, &cp); if(b==0||!mv_is_space_cp(cp)) break; start+=b; }
    size_t end = start;
    { size_t i = start; size_t last = start;
      while(i < len){ unsigned int cp; size_t b=mv_utf8_decode_cp(data+i, len-i, &cp); if(b==0) break; i+=b; if(!mv_is_space_cp(cp)) last=i; }
      end = last; }
    size_t n = end-start;
    char* out = (char*)mv_xmalloc(n+1);
    memcpy(out, data+start, n);
    out[n]=0;
    MoroVal r = mv_string_lit(out, n);
    free(out);
    return r;
}
static size_t mv_utf8_encode_cp(char* out, unsigned int cp){
    if(cp<0x80){ out[0]=(char)cp; return 1; }
    if(cp<0x800){ out[0]=(char)(0xC0|(cp>>6)); out[1]=(char)(0x80|(cp&0x3F)); return 2; }
    if(cp<0x10000){ out[0]=(char)(0xE0|(cp>>12)); out[1]=(char)(0x80|((cp>>6)&0x3F)); out[2]=(char)(0x80|(cp&0x3F)); return 3; }
    out[0]=(char)(0xF0|(cp>>18)); out[1]=(char)(0x80|((cp>>12)&0x3F)); out[2]=(char)(0x80|((cp>>6)&0x3F)); out[3]=(char)(0x80|(cp&0x3F)); return 4;
}
static unsigned int mv_cp_upper(unsigned int cp){
    if(cp>='a'&&cp<='z') return cp-32;
    if(cp>=0x00E0&&cp<=0x00F6) return cp-32;
    if(cp>=0x00F8&&cp<=0x00FE) return cp-32;
    if(cp>=0x0430&&cp<=0x044F) return cp-32;
    if(cp==0x0451) return 0x0401;
    if(cp>=0x03B1&&cp<=0x03C1) return cp-32;
    if(cp==0x03C2) return 0x03A3;
    if(cp>=0x03C3&&cp<=0x03CB) return cp-32;
    if(cp==0x03AC) return 0x0386;
    if(cp==0x03AD) return 0x0388;
    if(cp==0x03AE) return 0x0389;
    if(cp==0x03AF) return 0x038A;
    if(cp==0x03CC) return 0x038C;
    if(cp==0x03CD) return 0x038E;
    if(cp==0x03CE) return 0x038F;
    return cp;
}
static unsigned int mv_cp_lower(unsigned int cp){
    if(cp>='A'&&cp<='Z') return cp+32;
    if(cp>=0x00C0&&cp<=0x00D6) return cp+32;
    if(cp>=0x00D8&&cp<=0x00DE) return cp+32;
    if(cp>=0x0410&&cp<=0x042F) return cp+32;
    if(cp==0x0401) return 0x0451;
    if(cp>=0x0391&&cp<=0x03A1) return cp+32;
    if(cp>=0x03A4&&cp<=0x03AB) return cp+32;
    if(cp==0x0386) return 0x03AC;
    if(cp==0x0388) return 0x03AD;
    if(cp==0x0389) return 0x03AE;
    if(cp==0x038A) return 0x03AF;
    if(cp==0x038C) return 0x03CC;
    if(cp==0x038E) return 0x03CD;
    if(cp==0x038F) return 0x03CE;
    return cp;
}
static int mv_cp_is_letter(unsigned int cp){
    if((cp>='A'&&cp<='Z')||(cp>='a'&&cp<='z')) return 1;
    if(cp>=0x00C0&&cp<=0x00FF&&cp!=0x00D7&&cp!=0x00F7) return 1;
    if(cp>=0x0100&&cp<=0x024F) return 1;
    if(cp>=0x0370&&cp<=0x03FF) return 1;
    if(cp>=0x0400&&cp<=0x04FF) return 1;
    return 0;
}
static int mv_cp_is_ignorable(unsigned int cp){
    return (cp>=0x0300&&cp<=0x036F)||cp==0x200C||cp==0x200D||cp==0x2019||cp=='\'';
}
static MoroVal mv_case(MoroVal s, int upper, const char* fname){
    if(s.tag!=MV_STRING) moro_panic(fname);
    const char* data = s.as.str->data;
    size_t len = s.as.str->len;
    char* out = (char*)mv_xmalloc(len*3+1);
    size_t w=0, i=0;
    unsigned int prev_cp = 0;
    while(i<len){
        unsigned int cp; size_t b=mv_utf8_decode_cp(data+i, len-i, &cp);
        if(b==0) break;
        if(upper){
            const char* ex = NULL;
            if(cp==0x00DF) ex = "SS";
            else if(cp==0xFB00) ex = "FF";
            else if(cp==0xFB01) ex = "FI";
            else if(cp==0xFB02) ex = "FL";
            else if(cp==0xFB03) ex = "FFI";
            else if(cp==0xFB04) ex = "FFL";
            else if(cp==0xFB05||cp==0xFB06) ex = "ST";
            if(ex){ size_t el=strlen(ex); memcpy(out+w, ex, el); w+=el; }
            else if(cp==0x0149){ w+=mv_utf8_encode_cp(out+w, 0x02BC); out[w++]='N'; }
            else if(cp==0x01F0){ out[w++]='J'; w+=mv_utf8_encode_cp(out+w, 0x030C); }
            else { unsigned int mc = mv_cp_upper(cp); w += mv_utf8_encode_cp(out+w, mc); }
        } else {
            if(cp==0x0130){ out[w++]='i'; w+=mv_utf8_encode_cp(out+w, 0x0307); }
            else if(cp==0x03A3){
                int prev_letter = prev_cp!=0 && mv_cp_is_letter(prev_cp);
                int next_letter = 0;
                size_t j = i+b;
                while(j<len){ unsigned int nc; size_t nb=mv_utf8_decode_cp(data+j, len-j, &nc); if(nb==0) break; j+=nb; if(mv_cp_is_ignorable(nc)) continue; next_letter = mv_cp_is_letter(nc); break; }
                unsigned int mc = (prev_letter && !next_letter) ? 0x03C2 : 0x03C3;
                w += mv_utf8_encode_cp(out+w, mc);
            }
            else { unsigned int mc = mv_cp_lower(cp); w += mv_utf8_encode_cp(out+w, mc); }
        }
        if(!mv_cp_is_ignorable(cp)) prev_cp = cp;
        i += b;
    }
    MoroVal r = mv_string_lit(out, w);
    free(out);
    return r;
}
static MoroVal mv_to_upper(MoroVal s){ return mv_case(s, 1, "to_upper() expects string"); }
static MoroVal mv_to_lower(MoroVal s){ return mv_case(s, 0, "to_lower() expects string"); }
static MoroVal mv_repeat(MoroVal s, MoroVal n){
    if(s.tag!=MV_STRING) moro_panic("repeat() expects (string,int)");
    long long cnt;
    if(n.tag==MV_I64) cnt=(long long)n.as.i64;
    else if(n.tag==MV_I32) cnt=n.as.i32;
    else moro_panic("repeat() expects (string,int)");
    if(cnt<0) moro_panic("repeat() count must be non-negative");
    size_t slen = s.as.str->len;
    size_t total = slen * (size_t)cnt;
    char* out = (char*)mv_xmalloc(total+1);
    for(long long k=0;k<cnt;k++) memcpy(out + (size_t)k*slen, s.as.str->data, slen);
    out[total]=0;
    MoroVal r = mv_string_lit(out, total);
    free(out);
    return r;
}
static const char* mv_utf8_next(const char* p, const char* end);
static MoroVal mv_replace(MoroVal s, MoroVal from, MoroVal to){
    if(s.tag!=MV_STRING || from.tag!=MV_STRING || to.tag!=MV_STRING) moro_panic("replace() expects (string,string,string)");
    const char* src = s.as.str->data;
    const char* f = from.as.str->data;
    const char* t = to.as.str->data;
    size_t src_len=s.as.str->len, f_len=from.as.str->len, t_len=to.as.str->len;
    if(f_len==0){
        // insert `to` at every UTF-8 char boundary including both ends (matches interp/VM)
        const char* cend = src+src_len;
        size_t nchars=0; const char* cp=src;
        while(cp<cend){ cp = mv_utf8_next(cp, cend); nchars++; }
        size_t olen = src_len + (nchars+1)*t_len;
        char* obuf = (char*)mv_xmalloc(olen+1); char* w2 = obuf;
        const char* q = src;
        for(size_t i=0;i<=nchars;i++){ memcpy(w2,t,t_len); w2+=t_len; if(q<cend){ const char* nq = mv_utf8_next(q,cend); size_t cl=(size_t)(nq-q); memcpy(w2,q,cl); w2+=cl; q=nq; } }
        MoroVal rr = mv_string_lit(obuf, olen); free(obuf); return rr;
    }
    // count occurrences
    const char* send_r = src+src_len;
    size_t count=0;
    for(size_t i=0;i+f_len<=src_len;i++){ if(memcmp(src+i,f,f_len)==0){ count++; i+=f_len-1; } }
    size_t out_len = src_len + count*(t_len - f_len);
    char* out = (char*)mv_xmalloc(out_len+1);
    char* w = out;
    const char* cur = src;
    while(cur<send_r){
        const char* p=NULL;
        for(const char* q=cur;q+f_len<=send_r;q++){ if(memcmp(q,f,f_len)==0){ p=q; break; } }
        if(!p) break;
        size_t chunk = (size_t)(p-cur);
        memcpy(w, cur, chunk); w+=chunk;
        memcpy(w, t, t_len); w+=t_len;
        cur = p + f_len;
    }
    memcpy(w, cur, (size_t)(send_r-cur));
    MoroVal r = mv_string_lit(out, out_len);
    free(out);
    return r;
}
static MoroVal mv_split(MoroVal s, MoroVal sep){
    if(s.tag!=MV_STRING || sep.tag!=MV_STRING) moro_panic("split() expects (string,string)");
    const char* src = s.as.str->data;
    const char* d = sep.as.str->data;
    size_t dlen = sep.as.str->len;
    MoroVal arr = mv_array_empty();
    if(dlen==0){
        // split into chars (UTF-8 codepoints)
        const char* p = src;
        const char* seend = src + s.as.str->len;
        mv_push(&arr, mv_string(""));
        while(p<seend){
            size_t n=1; unsigned char c=(unsigned char)*p;
            if((c&0x80)==0) n=1; else if((c&0xE0)==0xC0) n=2; else if((c&0xF0)==0xE0) n=3; else if((c&0xF8)==0xF0) n=4;
            if(p+n > seend) n=1;
            char tmp[8]; memcpy(tmp,p,n); tmp[n]=0;
            mv_push(&arr, mv_string_lit(tmp, n));
            p+=n;
        }
        mv_push(&arr, mv_string("")); return arr;
    }
    const char* cur = src;
    const char* send_s = src + s.as.str->len;
    const char* found;
    while(cur<=send_s){
        found=NULL;
        if(dlen==0) break;
        for(const char* q=cur; q+dlen<=send_s; q++){ if(memcmp(q,d,dlen)==0){ found=q; break; } }
        if(!found) break;
        size_t n = (size_t)(found-cur);
        char* part = (char*)mv_xmalloc(n+1); memcpy(part,cur,n); part[n]=0;
        mv_push(&arr, mv_string_lit(part, n));
        free(part);
        cur = found + dlen;
    }
    mv_push(&arr, mv_string_lit(cur, (size_t)(send_s-cur)));
    return arr;
}
static MoroVal mv_join(MoroVal arr, MoroVal sep){
    if(arr.tag!=MV_ARRAY || sep.tag!=MV_STRING) moro_panic("join() expects ([string],string)");
    const char* d = sep.as.str->data;
    size_t dlen=sep.as.str->len;
    // compute total length
    size_t total=0;
    for(size_t i=0;i<arr.as.arr->len;i++){
        MoroVal it = arr.as.arr->items[i];
        if(it.tag!=MV_STRING) moro_panic("join() expects [string]");
        total += it.as.str->len;
        if(i+1<arr.as.arr->len) total += dlen;
    }
    char* out = (char*)mv_xmalloc(total+1);
    char* w = out;
    for(size_t i=0;i<arr.as.arr->len;i++){
        const char* s = arr.as.arr->items[i].as.str->data;
        size_t sl=arr.as.arr->items[i].as.str->len; memcpy(w,s,sl); w+=sl;
        if(i+1<arr.as.arr->len){ memcpy(w,d,dlen); w+=dlen; }
    }
    *w=0;
    MoroVal r = mv_string_lit(out, total);
    free(out);
    return r;
}
static const char* mv_utf8_next(const char* p, const char* end){
    if(p>=end) return end;
    unsigned char c = (unsigned char)*p;
    size_t n = 1;
    if((c&0x80)==0) n=1;
    else if((c&0xE0)==0xC0) n=2;
    else if((c&0xF0)==0xE0) n=3;
    else if((c&0xF8)==0xF0) n=4;
    if(p+n > end) n = (size_t)(end-p);
    return p+n;
}
static MoroVal mv_char_at(MoroVal s, MoroVal idxv){
    if(s.tag!=MV_STRING) moro_panic("char_at() expects string");
    if(idxv.tag!=MV_I64 && idxv.tag!=MV_I32) moro_panic("char_at() expects integer index");
    int64_t idx = idxv.tag==MV_I64 ? idxv.as.i64 : (int64_t)idxv.as.i32;
    if(idx < 0) return mv_option_none();
    const char* p = s.as.str->data;
    const char* end = p + s.as.str->len;
    int64_t i = 0;
    while(p < end){
        const char* next = mv_utf8_next(p,end);
        if(i == idx){
            size_t n = (size_t)(next-p);
            char* buf = (char*)mv_xmalloc(n+1); memcpy(buf,p,n); buf[n]=0;
            MoroVal r = mv_string_lit(buf, n); free(buf);
            return mv_option_some(r);
        }
        p = next; i++;
    }
    return mv_option_none();
}
static MoroVal mv_substring(MoroVal s, MoroVal startv, MoroVal lenv){
    if(s.tag!=MV_STRING) moro_panic("substring() expects string");
    if((startv.tag!=MV_I64 && startv.tag!=MV_I32) || (lenv.tag!=MV_I64 && lenv.tag!=MV_I32)) moro_panic("substring() expects integer start/len");
    int64_t start = startv.tag==MV_I64 ? startv.as.i64 : (int64_t)startv.as.i32;
    int64_t slen = lenv.tag==MV_I64 ? lenv.as.i64 : (int64_t)lenv.as.i32;
    const char* p = s.as.str->data;
    const char* end = p + s.as.str->len;
    int64_t char_len = 0; { const char* q = p; while(q < end){ char_len++; q = mv_utf8_next(q,end); } }
    if(start < 0 || slen < 0 || start > char_len || slen > char_len - start){ moro_panicf("substring() out of bounds: start=%lld, len=%lld, char_len=%lld",(long long)start,(long long)slen,(long long)char_len); }
    const char* startp = NULL;
    const char* endp = NULL;
    int64_t i = 0;
    const char* cur = p;
    while(cur <= end){
        if(i == start) startp = cur;
        if(i == start + slen){ endp = cur; break; }
        if(cur == end) break;
        cur = mv_utf8_next(cur,end);
        i++;
    }
    if(startp == NULL || endp == NULL){ moro_panicf("substring() out of bounds: start=%lld, len=%lld, char_len=%lld",(long long)start,(long long)slen,(long long)char_len); }
    size_t n = (size_t)(endp-startp);
    char* buf = (char*)mv_xmalloc(n+1); memcpy(buf,startp,n); buf[n]=0;
    MoroVal r = mv_string_lit(buf, n); free(buf);
    return r;
}
static MoroVal mv_index_of(MoroVal s, MoroVal needle){
    if(s.tag!=MV_STRING || needle.tag!=MV_STRING) moro_panic("index_of() expects (string,string)");
    const char* sp = s.as.str->data;
    const char* np = needle.as.str->data;
    if(needle.as.str->len==0) return mv_i64(0);
    // build codepoint offset map by scanning
    const char* send = sp + s.as.str->len;
    const char* nend = np + needle.as.str->len;
    // collect codepoint starts for s
    size_t scount=0; const char* cur=sp; while(cur<send){ scount++; cur=mv_utf8_next(cur,send); }
    size_t ncount=0; cur=np; while(cur<nend){ ncount++; cur=mv_utf8_next(cur,nend); }
    if(ncount==0) return mv_i64(0);
    if(ncount>scount) return mv_i64(-1);
    // naive search by codepoint index
    for(size_t i=0;i+ ncount <= scount;i++){
        // get byte ptrs for s[i] and s[i+ncount]
        const char* a=sp; for(size_t k=0;k<i;k++) a=mv_utf8_next(a,send);
        const char* b=a; for(size_t k=0;k<ncount;k++) b=mv_utf8_next(b,send);
        size_t alen=(size_t)(b-a);
        // compare needle bytes
        if(needle.as.str->len==alen && memcmp(a,np,alen)==0) return mv_i64((int64_t)i);
    }
    return mv_i64(-1);
}
static MoroVal mv_boolval(int b){ MoroVal v; v.tag=MV_BOOL; v.as.b=b; return v; }
static MoroVal mv_f64val(double x){ MoroVal v; v.tag=MV_F64; v.as.f64=x; return v; }
static MoroVal mv_is_empty(MoroVal v){
    if(v.tag==MV_ARRAY) return mv_boolval(v.as.arr->len==0);
    if(v.tag==MV_MAP) return mv_boolval(v.as.map->len==0);
    if(v.tag==MV_STRING) return mv_boolval(v.as.str->len==0);
    moro_panic("is_empty() expects array, string or map");
    return mv_unit();
}
static MoroVal mv_map_keys(MoroVal m){
    if(m.tag!=MV_MAP) moro_panic("map_keys() expects map");
    MoroVal arr = mv_array_empty();
    for(size_t i=0;i<m.as.map->len;i++) mv_push(&arr, mv_inc(m.as.map->items[i].k));
    return arr;
}
static MoroVal mv_map_values(MoroVal m){
    if(m.tag!=MV_MAP) moro_panic("map_values() expects map");
    MoroVal arr = mv_array_empty();
    for(size_t i=0;i<m.as.map->len;i++) mv_push(&arr, mv_inc(m.as.map->items[i].v));
    return arr;
}
static MoroVal mv_reverse(MoroVal v){
    if(v.tag!=MV_ARRAY) moro_panic("reverse() expects array");
    size_t n=v.as.arr->len;
    for(size_t i=0;i<n/2;i++){ MoroVal t=v.as.arr->items[i]; v.as.arr->items[i]=v.as.arr->items[n-1-i]; v.as.arr->items[n-1-i]=t; }
    return v;
}
static MoroVal mv_parse_float(MoroVal s){
    if(s.tag!=MV_STRING) moro_panic("parse_float() expects string");
    const char* p = s.as.str->data;
    const char* send = p + s.as.str->len;
    while(p<send){ unsigned int cp; size_t b=mv_utf8_decode_cp(p, (size_t)(send-p), &cp); if(b==0||!mv_is_space_cp(cp)) break; p+=b; }
    const char* e = p;
    { const char* q=p; while(q<send){ unsigned int cp; size_t b=mv_utf8_decode_cp(q, (size_t)(send-q), &cp); if(b==0) break; q+=b; if(!mv_is_space_cp(cp)) e=q; } }
    if(p>=e) return mv_result_err(mv_string("invalid float"));
    {
        const char* q=p; int neg=0;
        if(q<e && (*q=='+'||*q=='-')){ neg=(*q=='-'); q++; }
        size_t wl = (size_t)(e-q);
        char low[16];
        if(wl<sizeof(low)){
            for(size_t i=0;i<wl;i++){ char c=q[i]; if(c>='A'&&c<='Z') c=(char)(c-'A'+'a'); low[i]=c; }
            low[wl]=0;
            if(strcmp(low,"inf")==0||strcmp(low,"infinity")==0) return mv_result_ok(mv_f64val(neg?-INFINITY:INFINITY));
            if(strcmp(low,"nan")==0) return mv_result_ok(mv_f64val(NAN));
        }
    }
    {
        const char* q=p;
        if(q<e && (*q=='+'||*q=='-')) q++;
        size_t digits_before=0; while(q<e && *q>='0'&&*q<='9'){ q++; digits_before++; }
        size_t digits_after=0;
        if(q<e && *q=='.'){ q++; while(q<e && *q>='0'&&*q<='9'){ q++; digits_after++; } }
        if(digits_before==0 && digits_after==0) return mv_result_err(mv_string("invalid float"));
        if(q<e && (*q=='e'||*q=='E')){
            q++;
            if(q<e && (*q=='+'||*q=='-')) q++;
            size_t ed=0; while(q<e && *q>='0'&&*q<='9'){ q++; ed++; }
            if(ed==0) return mv_result_err(mv_string("invalid float"));
        }
        if(q!=e) return mv_result_err(mv_string("invalid float"));
    }
    char* endp=NULL;
    double v = strtod(p, &endp);
    if((const char*)endp!=e) return mv_result_err(mv_string("invalid float"));
    return mv_result_ok(mv_f64val(v));
}
static MoroVal mv_parse_int(MoroVal s){
    if(s.tag!=MV_STRING) moro_panic("parse_int() expects string");
    const char* p = s.as.str->data;
    const char* send = p + s.as.str->len;
    while(p<send){ unsigned int cp; size_t b=mv_utf8_decode_cp(p, (size_t)(send-p), &cp); if(b==0||!mv_is_space_cp(cp)) break; p+=b; }
    char* endp=NULL;
    errno = 0;
    long long v = strtoll(p, &endp, 10);
    if(p==endp) return mv_result_err(mv_string("invalid integer"));
    while(endp<send){ unsigned int cp; size_t b=mv_utf8_decode_cp(endp, (size_t)(send-endp), &cp); if(b==0||!mv_is_space_cp(cp)) break; endp+=b; }
    if((const char*)endp!=send || errno==ERANGE) return mv_result_err(mv_string("invalid integer"));
    return mv_result_ok(mv_i64((int64_t)v));
}
static bool mv_is_num(MoroVal v){ return v.tag==MV_I32||v.tag==MV_I64||v.tag==MV_F64; }
static double mv_num_val(MoroVal v){ if(v.tag==MV_F64) return v.as.f64; if(v.tag==MV_I32) return (double)v.as.i32; return (double)v.as.i64; }
static MoroVal mv_dot_method(const char* name, MoroVal* args, int argc){
    (void)argc;
    if(strcmp(name,"len")==0) return mv_len(args[0]);
    if(strcmp(name,"trim")==0) return mv_trim(args[0]);
    if(strcmp(name,"split")==0) return mv_split(args[0], args[1]);
    if(strcmp(name,"replace")==0) return mv_replace(args[0], args[1], args[2]);
    if(strcmp(name,"contains")==0) return mv_contains(args[0], args[1]);
    if(strcmp(name,"starts_with")==0) return mv_starts_with(args[0], args[1]);
    if(strcmp(name,"ends_with")==0) return mv_ends_with(args[0], args[1]);
    if(strcmp(name,"char_at")==0) return mv_char_at(args[0], args[1]);
    if(strcmp(name,"substring")==0) return mv_substring(args[0], args[1], args[2]);
    if(strcmp(name,"index_of")==0) return mv_index_of(args[0], args[1]);
    if(strcmp(name,"parse_int")==0) return mv_parse_int(args[0]);
    if(strcmp(name,"parse_float")==0) return mv_parse_float(args[0]);
    if(strcmp(name,"is_empty")==0) return mv_is_empty(args[0]);
    if(strcmp(name,"keys")==0) return mv_map_keys(args[0]);
    if(strcmp(name,"values")==0) return mv_map_values(args[0]);
    if(strcmp(name,"reverse")==0) return mv_reverse(args[0]);
    if(strcmp(name,"clone")==0){
        switch(args[0].tag){
            case MV_STRING: case MV_ARRAY: case MV_MAP: case MV_STRUCT: case MV_ENUM: return mv_clone(args[0]);
            default: {
                const char* tn = args[0].tag==MV_I32?"i32":args[0].tag==MV_I64?"i64":args[0].tag==MV_F64?"f64":args[0].tag==MV_BOOL?"bool":args[0].tag==MV_OPTION?"Option":args[0].tag==MV_RESULT?"Result":args[0].tag==MV_UNIT?"()":"fn";
                moro_panicf("cannot call method 'clone' on %s: expected a struct value", tn);
                return mv_unit();
            }
        }
    }
    moro_panicf("unknown dot method '%s'", name);
    return mv_unit();
}
static bool mv_eq(MoroVal a, MoroVal b){
    if((a.tag==MV_I32||a.tag==MV_I64)&&(b.tag==MV_I32||b.tag==MV_I64)) return (a.tag==MV_I32?a.as.i32:a.as.i64)==(b.tag==MV_I32?b.as.i32:b.as.i64);
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_num_val(a)==mv_num_val(b);
    if(a.tag!=b.tag) return false;
    switch(a.tag){
        case MV_UNIT: return true;
        case MV_I32: return a.as.i32==b.as.i32;
        case MV_I64: return a.as.i64==b.as.i64;
        case MV_BOOL: return a.as.b==b.as.b;
        case MV_STRING: return a.as.str->len==b.as.str->len && memcmp(a.as.str->data,b.as.str->data,a.as.str->len)==0;
        case MV_ARRAY: {
            if(a.as.arr->len != b.as.arr->len) return false;
            for(size_t i=0;i<a.as.arr->len;i++) if(!mv_eq(a.as.arr->items[i], b.as.arr->items[i])) return false;
            return true;
        }
        case MV_MAP: {
            if(a.as.map->len != b.as.map->len) return false;
            for(size_t i=0;i<a.as.map->len;i++){
                if(!mv_eq(a.as.map->items[i].k, b.as.map->items[i].k)) return false;
                if(!mv_eq(a.as.map->items[i].v, b.as.map->items[i].v)) return false;
            }
            return true;
        }
        case MV_OPTION: {
            if(a.as.opt->has != b.as.opt->has) return false;
            if(!a.as.opt->has) return true;
            return mv_eq(a.as.opt->val, b.as.opt->val);
        }
        case MV_RESULT: {
            if(a.as.res->ok != b.as.res->ok) return false;
            return mv_eq(a.as.res->val, b.as.res->val);
        }
        case MV_STRUCT: {
            if(!mv_enum_name_eq(a.as.st->name, b.as.st->name)) return false;
            if(a.as.st->nfields != b.as.st->nfields) return false;
            for(size_t i=0;i<a.as.st->nfields;i++){
                if(strcmp(a.as.st->fields[i].name, b.as.st->fields[i].name)!=0) return false;
                if(!mv_eq(a.as.st->fields[i].val, b.as.st->fields[i].val)) return false;
            }
            return true;
        }
        case MV_ENUM: {
            if(!mv_enum_name_eq(a.as.en->name, b.as.en->name)) return false;
            if(strcmp(a.as.en->variant, b.as.en->variant)!=0) return false;
            if(a.as.en->nfields != b.as.en->nfields) return false;
            for(size_t i=0;i<a.as.en->nfields;i++) if(!mv_eq(a.as.en->fields[i], b.as.en->fields[i])) return false;
            return true;
        }
        case MV_CLOSURE: {
            if(!a.as.clos || !b.as.clos) return a.as.clos==b.as.clos;
            if(a.as.clos->fn != b.as.clos->fn || a.as.clos->ncaps != b.as.clos->ncaps) return false;
            for(size_t i=0;i<a.as.clos->ncaps;i++) if(!mv_eq(a.as.clos->caps[i], b.as.clos->caps[i])) return false;
            return true;
        }
        default: return false;
    }
}
static int mv_map_find(MoroVal m, MoroVal k){ for(size_t i=0;i<m.as.map->len;i++) if(mv_eq(m.as.map->items[i].k, k)) return (int)i; return -1; }
static MoroVal mv_map_insert(MoroVal m, MoroVal k, MoroVal v){
    if(m.tag!=MV_MAP) moro_panic("map_insert() expects (map, key, value)");
    MVMap* mm=m.as.map; int idx=mv_map_find(m,k);
    if(idx>=0){ mv_dec(&mm->items[idx].v); mm->items[idx].v=mv_inc(v); return mv_unit(); }
    if(mm->len==mm->cap){ mm->cap*=2; mm->items=(struct MVMapEntry*)mv_xrealloc(mm->items, mm->cap*sizeof(struct MVMapEntry)); }
    mm->items[mm->len].k=mv_inc(k); mm->items[mm->len].v=mv_inc(v); mm->len++;
    return mv_unit();
}
static MoroVal mv_map_get(MoroVal m, MoroVal k){ if(m.tag!=MV_MAP) moro_panic("map_get() expects (map, key)"); int idx=mv_map_find(m,k); if(idx<0) return mv_option_none(); return mv_option_some(mv_inc(m.as.map->items[idx].v)); }
static MoroVal mv_map_contains(MoroVal m, MoroVal k){ if(m.tag!=MV_MAP) moro_panic("map_contains() expects (map, key)"); return mv_bool(mv_map_find(m,k)>=0); }
static MoroVal mv_map_remove(MoroVal m, MoroVal k){
    if(m.tag!=MV_MAP) moro_panic("map_remove() expects (map, key)");
    int idx=mv_map_find(m,k); if(idx<0) return mv_option_none();
    MVMap* mm=m.as.map; MoroVal out=mv_inc(mm->items[idx].v);
    mv_dec(&mm->items[idx].k); mv_dec(&mm->items[idx].v);
    for(size_t i=(size_t)idx+1;i<mm->len;i++) mm->items[i-1]=mm->items[i];
    mm->len--;
    return mv_option_some(out);
}
static int mv_sort_cmp(const void* pa, const void* pb){
    MoroVal a=*(const MoroVal*)pa; MoroVal b=*(const MoroVal*)pb;
    if(a.tag==MV_STRING && b.tag==MV_STRING){ size_t mn=a.as.str->len<b.as.str->len?a.as.str->len:b.as.str->len; int c=memcmp(a.as.str->data,b.as.str->data,mn); if(c) return c; return a.as.str->len<b.as.str->len?-1:a.as.str->len>b.as.str->len?1:0; }
    if((a.tag==MV_I32||a.tag==MV_I64)&&(b.tag==MV_I32||b.tag==MV_I64)){ int64_t x=a.tag==MV_I32?a.as.i32:a.as.i64; int64_t y=b.tag==MV_I32?b.as.i32:b.as.i64; return x<y?-1:x>y?1:0; }
    if(mv_is_num(a) && mv_is_num(b)){ double x=mv_num_val(a), y=mv_num_val(b); int xn=isnan(x), yn=isnan(y); if(xn&&yn) return 0; if(xn) return 1; if(yn) return -1; return x<y?-1:x>y?1:0; }
    moro_panic("sort() expects [i64], [f64] or [string] array"); return 0;
}
static void mv_sort_range(MoroVal* items, MoroVal* tmp, size_t lo, size_t hi){
    if(hi-lo<2) return;
    size_t mid = lo+(hi-lo)/2;
    mv_sort_range(items,tmp,lo,mid); mv_sort_range(items,tmp,mid,hi);
    size_t i=lo, j=mid, k=lo;
    while(i<mid && j<hi){ if(mv_sort_cmp(&items[j],&items[i])<0) tmp[k++]=items[j++]; else tmp[k++]=items[i++]; }
    while(i<mid) tmp[k++]=items[i++];
    while(j<hi) tmp[k++]=items[j++];
    for(size_t t=lo;t<hi;t++) items[t]=tmp[t];
}
static MoroVal mv_sort(MoroVal a){ if(a.tag!=MV_ARRAY) moro_panic("sort() expects array"); if(a.as.arr->len>1){ MoroVal* tmp=(MoroVal*)mv_xmalloc(a.as.arr->len*sizeof(MoroVal)); mv_sort_range(a.as.arr->items,tmp,0,a.as.arr->len); free(tmp); } return mv_unit(); }
static MoroVal mv_sqrt(MoroVal a){ if(a.tag==MV_I32) return mv_f64(sqrt((double)a.as.i32)); if(a.tag==MV_I64) return mv_f64(sqrt((double)a.as.i64)); if(a.tag==MV_F64) return mv_f64(sqrt(a.as.f64)); moro_panic("sqrt() expects a number"); return mv_unit(); }
static bool mv_lt(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32) return a.as.i32 < b.as.i32;
    if(a.tag==MV_I64 && b.tag==MV_I64) return a.as.i64 < b.as.i64;
    if(a.tag==MV_I32 && b.tag==MV_I64) return (int64_t)a.as.i32 < b.as.i64;
    if(a.tag==MV_I64 && b.tag==MV_I32) return a.as.i64 < (int64_t)b.as.i32;
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_num_val(a) < mv_num_val(b);
    if(a.tag==MV_STRING && b.tag==MV_STRING){ size_t mn=a.as.str->len<b.as.str->len?a.as.str->len:b.as.str->len; int c=memcmp(a.as.str->data,b.as.str->data,mn); return c!=0 ? c<0 : a.as.str->len<b.as.str->len; }
    moro_panic("invalid comparison"); return false;
}
static MoroVal mv_abs(MoroVal v){
    if(v.tag==MV_I32) return v.as.i32==INT32_MIN ? mv_i64(-(int64_t)v.as.i32) : mv_i32(v.as.i32>=0 ? v.as.i32 : -v.as.i32);
    if(v.tag==MV_I64) return mv_i64(v.as.i64==INT64_MIN || v.as.i64>=0 ? v.as.i64 : -v.as.i64);
    if(v.tag==MV_F64) return mv_f64(fabs(v.as.f64));
    moro_panic("abs() expects i32, i64 or f64"); return mv_unit();
}
static double mv_fmin_r(double a,double b){ if(a!=a) return b; if(b!=b) return a; return a<b?a:b; }
static double mv_fmax_r(double a,double b){ if(a!=a) return b; if(b!=b) return a; return a>b?a:b; }
static MoroVal mv_min(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32) return mv_i32(a.as.i32 < b.as.i32 ? a.as.i32 : b.as.i32);
    if(a.tag==MV_I64 && b.tag==MV_I64) return mv_i64(a.as.i64 < b.as.i64 ? a.as.i64 : b.as.i64);
    if((a.tag==MV_I32||a.tag==MV_I64) && (b.tag==MV_I32||b.tag==MV_I64)){ int64_t x=a.tag==MV_I32?a.as.i32:a.as.i64; int64_t y=b.tag==MV_I32?b.as.i32:b.as.i64; return mv_i64(x<y?x:y); }
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_f64(mv_fmin_r(mv_num_val(a),mv_num_val(b)));
    moro_panic("min() expects two numbers (i32, i64 or f64; same kind unless one is f64)"); return mv_unit();
}
static MoroVal mv_max(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32) return mv_i32(a.as.i32 > b.as.i32 ? a.as.i32 : b.as.i32);
    if(a.tag==MV_I64 && b.tag==MV_I64) return mv_i64(a.as.i64 > b.as.i64 ? a.as.i64 : b.as.i64);
    if((a.tag==MV_I32||a.tag==MV_I64) && (b.tag==MV_I32||b.tag==MV_I64)){ int64_t x=a.tag==MV_I32?a.as.i32:a.as.i64; int64_t y=b.tag==MV_I32?b.as.i32:b.as.i64; return mv_i64(x>y?x:y); }
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_f64(mv_fmax_r(mv_num_val(a),mv_num_val(b)));
    moro_panic("max() expects two numbers (i32, i64 or f64; same kind unless one is f64)"); return mv_unit();
}
static MoroVal mv_clamp(MoroVal x, MoroVal lo, MoroVal hi){
    if(x.tag==MV_I32 && lo.tag==MV_I32 && hi.tag==MV_I32){ int32_t v=x.as.i32; if(v<lo.as.i32) v=lo.as.i32; if(v>hi.as.i32) v=hi.as.i32; return mv_i32(v); }
    if(x.tag==MV_I64 && lo.tag==MV_I64 && hi.tag==MV_I64){ int64_t v=x.as.i64; if(v<lo.as.i64) v=lo.as.i64; if(v>hi.as.i64) v=hi.as.i64; return mv_i64(v); }
    if(mv_is_num(x) && mv_is_num(lo) && mv_is_num(hi) && (x.tag==MV_F64||lo.tag==MV_F64||hi.tag==MV_F64)){ double v=mv_num_val(x), l=mv_num_val(lo), h=mv_num_val(hi); return mv_f64(mv_fmin_r(mv_fmax_r(v,l),h)); }
    if(mv_is_num(x) && mv_is_num(lo) && mv_is_num(hi)){ int64_t v=x.tag==MV_I32?(int64_t)x.as.i32:x.as.i64; int64_t l=lo.tag==MV_I32?(int64_t)lo.as.i32:lo.as.i64; int64_t h=hi.tag==MV_I32?(int64_t)hi.as.i32:hi.as.i64; if(v<l) v=l; if(v>h) v=h; return mv_i64(v); }
    moro_panic("clamp() expects three numbers (i32, i64 or f64; same kind unless one is f64)"); return mv_unit();
}
static MoroVal mv_sign(MoroVal v){
    if(v.tag==MV_I32) return mv_i32((v.as.i32>0) - (v.as.i32<0));
    if(v.tag==MV_I64) return mv_i64((int64_t)((v.as.i64>0) - (v.as.i64<0)));
    if(v.tag==MV_F64) return mv_f64(v.as.f64>0.0?1.0:(v.as.f64<0.0?-1.0:0.0));
    moro_panic("sign() expects i32, i64 or f64"); return mv_unit();
}
static MoroVal mv_pow(MoroVal base, MoroVal exp){
    if(base.tag==MV_I32 && exp.tag==MV_I32){
        if(exp.as.i32 < 0) moro_panic("pow() exponent must be >= 0");
        uint64_t r=1, b=(uint64_t)(int64_t)base.as.i32; uint32_t e=(uint32_t)exp.as.i32;
        while(e>0){ if(e&1) r*=b; b*=b; e>>=1; }
        return mv_i64((int64_t)r);
    }
    if(base.tag==MV_I64 && exp.tag==MV_I64){
        if(exp.as.i64 < 0) moro_panic("pow() exponent must be >= 0");
        uint64_t r=1, b=(uint64_t)base.as.i64; uint64_t e=(uint64_t)exp.as.i64;
        while(e>0){ if(e&1) r*=b; b*=b; e>>=1; }
        return mv_i64((int64_t)r);
    }
    if((base.tag==MV_I32||base.tag==MV_I64) && (exp.tag==MV_I32||exp.tag==MV_I64)){ int64_t b=base.tag==MV_I32?(int64_t)base.as.i32:base.as.i64; int64_t e=exp.tag==MV_I32?(int64_t)exp.as.i32:exp.as.i64; if(e<0) moro_panic("pow() exponent must be >= 0"); uint64_t r=1, bb=(uint64_t)b; uint64_t ee=(uint64_t)e; while(ee>0){ if(ee&1) r*=bb; bb*=bb; ee>>=1; } return mv_i64((int64_t)r); }
    moro_panic("pow() expects two integers of same type"); return mv_unit();
}
static MoroVal mv_to_string(MoroVal v){
    switch(v.tag){
        case MV_STRING: return mv_clone(v);
        case MV_I32: { char buf[32]; snprintf(buf,sizeof(buf),"%d",v.as.i32); return mv_string(buf); }
        case MV_I64: { char buf[32]; snprintf(buf,sizeof(buf),"%lld",(long long)v.as.i64); return mv_string(buf); }
        case MV_F64: { char buf[400]; mv_format_f64(v.as.f64, buf, sizeof(buf)); return mv_string(buf); }
        case MV_BOOL: return mv_string(v.as.b?"true":"false");
        case MV_CLOSURE: return mv_string("<fn>");
        default: return mv_string("<value>");
    }
}
static MoroVal mv_add(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32) return mv_i64((int64_t)a.as.i32+(int64_t)b.as.i32);
    if(a.tag==MV_I64 && b.tag==MV_I64) return mv_i64(a.as.i64+b.as.i64);
    if(a.tag==MV_I32 && b.tag==MV_I64) return mv_i64((int64_t)a.as.i32+b.as.i64);
    if(a.tag==MV_I64 && b.tag==MV_I32) return mv_i64(a.as.i64+(int64_t)b.as.i32);
    if(a.tag==MV_STRING && b.tag==MV_STRING){
        size_t la=a.as.str?a.as.str->len:0; size_t lb=b.as.str?b.as.str->len:0;
        char* buf=(char*)mv_xmalloc(la+lb+1);
        if(la) memcpy(buf,a.as.str->data,la); if(lb) memcpy(buf+la,b.as.str->data,lb); buf[la+lb]='\0';
        MoroVal r; r.tag=MV_STRING; r.as.str=mv_string_new(buf, la+lb); free(buf); return r;
    }
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_f64(mv_num_val(a)+mv_num_val(b));
    moro_panic("invalid add"); return mv_unit();
}
static MoroVal mv_sub(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32) return mv_i64((int64_t)a.as.i32-(int64_t)b.as.i32);
    if(a.tag==MV_I64 && b.tag==MV_I64) return mv_i64(a.as.i64-b.as.i64);
    if(a.tag==MV_I32 && b.tag==MV_I64) return mv_i64((int64_t)a.as.i32-b.as.i64);
    if(a.tag==MV_I64 && b.tag==MV_I32) return mv_i64(a.as.i64-(int64_t)b.as.i32);
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_f64(mv_num_val(a)-mv_num_val(b));
    moro_panic("invalid sub"); return mv_unit();
}
static MoroVal mv_str_repeat(MoroVal s, int64_t n){
    if(n<0) moro_panic("string * count must be non-negative");
    if(n<=0 || !s.as.str || s.as.str->len==0) return mv_string("");
    size_t total=s.as.str->len*(size_t)n; char* buf=(char*)mv_xmalloc(total+1);
    for(int64_t i=0;i<n;i++) memcpy(buf+(size_t)i*s.as.str->len, s.as.str->data, s.as.str->len);
    MoroVal v; v.tag=MV_STRING; v.as.str=mv_string_new(buf,total); free(buf); return v;
}
static MoroVal mv_mul(MoroVal a, MoroVal b){
    if(a.tag==MV_STRING && (b.tag==MV_I32||b.tag==MV_I64)) return mv_str_repeat(a, b.tag==MV_I32?(int64_t)b.as.i32:b.as.i64);
    if(b.tag==MV_STRING && (a.tag==MV_I32||a.tag==MV_I64)) return mv_str_repeat(b, a.tag==MV_I32?(int64_t)a.as.i32:a.as.i64);
    if(a.tag==MV_I32 && b.tag==MV_I32) return mv_i64((int64_t)a.as.i32*(int64_t)b.as.i32);
    if(a.tag==MV_I64 && b.tag==MV_I64) return mv_i64(a.as.i64*b.as.i64);
    if(a.tag==MV_I32 && b.tag==MV_I64) return mv_i64((int64_t)a.as.i32*b.as.i64);
    if(a.tag==MV_I64 && b.tag==MV_I32) return mv_i64(a.as.i64*(int64_t)b.as.i32);
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)) return mv_f64(mv_num_val(a)*mv_num_val(b));
    moro_panic("invalid mul"); return mv_unit();
}
static MoroVal mv_div(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32){ if(b.as.i32==0) moro_panic("division by zero"); return mv_i64((int64_t)a.as.i32/(int64_t)b.as.i32); }
    if(a.tag==MV_I64 && b.tag==MV_I64){ if(b.as.i64==0) moro_panic("division by zero"); if(a.as.i64==INT64_MIN && b.as.i64==-1) return mv_i64(INT64_MIN); return mv_i64(a.as.i64/b.as.i64); }
    if(a.tag==MV_I32 && b.tag==MV_I64){ if(b.as.i64==0) moro_panic("division by zero"); return mv_i64((int64_t)a.as.i32/b.as.i64); }
    if(a.tag==MV_I64 && b.tag==MV_I32){ if(b.as.i32==0) moro_panic("division by zero"); if(a.as.i64==INT64_MIN && b.as.i32==-1) return mv_i64(INT64_MIN); return mv_i64(a.as.i64/(int64_t)b.as.i32); }
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)){ double bb=mv_num_val(b); if(bb==0.0) moro_panic("division by zero"); return mv_f64(mv_num_val(a)/bb); }
    moro_panic("invalid div"); return mv_unit();
}
static MoroVal mv_mod(MoroVal a, MoroVal b){
    if(a.tag==MV_I32 && b.tag==MV_I32){ if(b.as.i32==0) moro_panic("modulo by zero"); return mv_i64((int64_t)a.as.i32%(int64_t)b.as.i32); }
    if(a.tag==MV_I64 && b.tag==MV_I64){ if(b.as.i64==0) moro_panic("modulo by zero"); if(a.as.i64==INT64_MIN && b.as.i64==-1) return mv_i64(0); return mv_i64(a.as.i64%b.as.i64); }
    if(a.tag==MV_I32 && b.tag==MV_I64){ if(b.as.i64==0) moro_panic("modulo by zero"); return mv_i64((int64_t)a.as.i32%b.as.i64); }
    if(a.tag==MV_I64 && b.tag==MV_I32){ if(b.as.i32==0) moro_panic("modulo by zero"); if(a.as.i64==INT64_MIN && b.as.i32==-1) return mv_i64(0); return mv_i64(a.as.i64%(int64_t)b.as.i32); }
    if((a.tag==MV_F64||b.tag==MV_F64) && mv_is_num(a) && mv_is_num(b)){ double bb=mv_num_val(b); if(bb==0.0) moro_panic("modulo by zero"); return mv_f64(fmod(mv_num_val(a),bb)); }
    moro_panic("invalid mod"); return mv_unit();
}
static MoroVal mv_neg(MoroVal a){
    if(a.tag==MV_I32) return a.as.i32==INT32_MIN ? mv_i64(-(int64_t)a.as.i32) : mv_i32(-a.as.i32);
    if(a.tag==MV_I64) return mv_i64(a.as.i64==INT64_MIN ? INT64_MIN : -a.as.i64);
    if(a.tag==MV_F64) return mv_f64(-a.as.f64);
    moro_panic("invalid neg"); return mv_unit();
}
static MoroVal mv_not(MoroVal a){ if(a.tag!=MV_BOOL) moro_panic("invalid not"); return mv_bool(!a.as.b); }
"##;
