pub mod ast;
pub mod bytecode;
pub mod codegen_c;
pub mod error;
pub mod fmt;
pub mod interpreter;
pub mod lexer;
pub mod parser;
pub mod token;
pub mod typecheck;

use std::collections::{HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::fs;
use std::path::{Path, PathBuf};

/// Runs `f` on a thread named "main" with a large stack so deeply
/// recursive Moro programs do not overflow the host stack. Tries
/// decreasing stack sizes (some platforms cap thread stacks) and
/// finally falls back to running inline. Panics in the worker are
/// resumed on the calling thread (preserving panic/exit behavior).
fn with_big_stack<T>(f: impl Fn() -> T + Sync) -> T
where
    T: Send,
{
    const SIZES: [usize; 4] = [
        8 * 1024 * 1024 * 1024,
        2 * 1024 * 1024 * 1024,
        512 * 1024 * 1024,
        64 * 1024 * 1024,
    ];
    for size in SIZES {
        let spawned = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("main".to_string())
                .stack_size(size)
                .spawn_scoped(scope, &f)
                .map(|handle| handle.join())
        });
        match spawned {
            Ok(Ok(v)) => return v,
            Ok(Err(payload)) => std::panic::resume_unwind(payload),
            Err(_) => continue,
        }
    }
    f()
}

pub fn fmt_source(source: &str, path: &str) -> Result<String, error::MoroError> {
    let tokens = lexer::lex(source, path)?;
    parser::parse(&tokens, path)?;
    Ok(fmt::format_source(source))
}

/// Formats the file at `path` in place (unless `check`), returning
/// whether the contents changed.
pub fn format_file(path: &str, check: bool) -> Result<bool, error::MoroError> {
    let source = fs::read_to_string(path)
        .map_err(|e| error::MoroError::runtime(format!("cannot read '{}': {}", path, e)))?;
    let formatted = fmt_source(&source, path)?;
    let changed = formatted != source;
    if changed && !check {
        fs::write(path, &formatted)
            .map_err(|e| error::MoroError::runtime(format!("cannot write '{}': {}", path, e)))?;
    }
    Ok(changed)
}

pub fn run(source: &str, path: &str) -> Result<(), error::MoroError> {
    run_with_args(source, path, &[])
}

pub fn run_with_args(source: &str, path: &str, program_args: &[String]) -> Result<(), error::MoroError> {
    let load = load_streaming(source, path)?;
    let (main_skel, _mod_skels) = skeleton_maps(&load);
    check_streaming(&load)?;
    require_main(&main_skel, path)?;
    with_big_stack(|| -> Result<(), error::MoroError> {
        let mut interp = build_interpreter_streaming(&load, program_args)?;
        interpreter::run_prepared(&mut interp)
    })?;
    Ok(())
}

pub fn check(source: &str, path: &str) -> Result<(), error::MoroError> {
    let load = load_streaming(source, path)?;
    let (main_skel, _mod_skels) = skeleton_maps(&load);
    check_streaming(&load)?;
    require_main(&main_skel, path)?;
    Ok(())
}

fn parse_loaded(source: &str, path: &str) -> Result<ast::Program, error::MoroError> {
    let tokens = lexer::lex(source, path)?;
    parser::parse(&tokens, path)
}

#[allow(dead_code)]
fn load_modules(program: &ast::Program, base_path: &str) -> Result<HashMap<String, ast::Program>, error::MoroError> {
    Ok(load_modules_with_sources(program, base_path)?.0)
}

type ModulesWithSources = (HashMap<String, ast::Program>, Vec<(PathBuf, String)>);

fn load_modules_with_sources(program: &ast::Program, base_path: &str) -> Result<ModulesWithSources, error::MoroError> {
    let mut modules = HashMap::new();
    let mut visiting = HashSet::new();
    let mut sources = Vec::new();
    let base_dir = Path::new(base_path).parent().unwrap_or(Path::new("."));
    for imp in &program.imports {
        load_module_recursive(&imp.path, base_dir, &mut modules, &mut visiting, &mut sources)?;
    }
    Ok((modules, sources))
}

fn load_module_recursive(import_path: &str, base_dir: &Path, modules: &mut HashMap<String, ast::Program>, visiting: &mut HashSet<PathBuf>, sources: &mut Vec<(PathBuf, String)>) -> Result<(), error::MoroError> {
    let resolved = resolve_import_path(import_path, base_dir);
    let key = resolved.to_string_lossy().to_string();
    if modules.contains_key(&key) { return Ok(()); }
    let canon = resolved.canonicalize().unwrap_or(resolved.clone());
    if !visiting.insert(canon.clone()) {
        return Err(error::MoroError::type_err(format!("cyclic import: {}", import_path), None));
    }
    let source = fs::read_to_string(&resolved).map_err(|e| error::MoroError::runtime(format!("cannot read import '{}': {}", import_path, e)))?;
    sources.push((resolved.clone(), source.clone()));
    let program = parse_loaded(&source, &key)?;
    let mod_dir = resolved.parent().unwrap_or(Path::new("."));
    for imp in &program.imports {
        load_module_recursive(&imp.path, mod_dir, modules, visiting, sources)?;
    }
    visiting.remove(&canon);
    modules.insert(key, program);
    Ok(())
}


// ---------- Streaming (signature-first) pipeline ----------
// The whole-program AST (all function bodies of main + all modules) is never
// materialized at once: scan_stream produces a signature skeleton plus one
// token chunk per body; each chunk is parsed, typechecked and compiled /
// emitted / registered one at a time and then dropped.

struct StreamUnit {
    streamed: parser::StreamedFile,
    path: String,
}

struct StreamingLoad {
    main: StreamUnit,
    modules: HashMap<String, StreamUnit>,
    dep_sources: Vec<(PathBuf, String)>,
}

fn scan_source(source: &str, path: &str) -> Result<StreamUnit, error::MoroError> {
    let tokens = lexer::lex(source, path)?;
    let streamed = parser::scan_stream(&tokens, path)?;
    Ok(StreamUnit { streamed, path: path.to_string() })
}

fn load_stream_module(
    import_path: &str,
    base_dir: &Path,
    modules: &mut HashMap<String, StreamUnit>,
    visiting: &mut HashSet<PathBuf>,
    dep_sources: &mut Vec<(PathBuf, String)>,
) -> Result<(), error::MoroError> {
    let resolved = resolve_import_path(import_path, base_dir);
    let key = resolved.to_string_lossy().to_string();
    if modules.contains_key(&key) { return Ok(()); }
    let canon = resolved.canonicalize().unwrap_or(resolved.clone());
    if !visiting.insert(canon.clone()) {
        return Err(error::MoroError::type_err(format!("cyclic import: {}", import_path), None));
    }
    let source = fs::read_to_string(&resolved).map_err(|e| error::MoroError::runtime(format!("cannot read import '{}': {}", import_path, e)))?;
    dep_sources.push((resolved.clone(), source.clone()));
    let unit = scan_source(&source, &key)?;
    let mod_dir = resolved.parent().unwrap_or(Path::new(".")).to_path_buf();
    for imp in &unit.streamed.skeleton.imports {
        load_stream_module(&imp.path.clone(), &mod_dir, modules, visiting, dep_sources)?;
    }
    visiting.remove(&canon);
    modules.insert(key, unit);
    Ok(())
}

fn load_streaming(main_source: &str, main_path: &str) -> Result<StreamingLoad, error::MoroError> {
    let main = scan_source(main_source, main_path)?;
    let mut modules: HashMap<String, StreamUnit> = HashMap::new();
    let mut visiting: HashSet<PathBuf> = HashSet::new();
    let mut dep_sources: Vec<(PathBuf, String)> = Vec::new();
    let base_dir = Path::new(main_path).parent().unwrap_or(Path::new(".")).to_path_buf();
    for imp in &main.streamed.skeleton.imports {
        load_stream_module(&imp.path.clone(), &base_dir, &mut modules, &mut visiting, &mut dep_sources)?;
    }
    Ok(StreamingLoad { main, modules, dep_sources })
}

fn skeleton_maps(load: &StreamingLoad) -> (ast::Program, HashMap<String, ast::Program>) {
    (
        load.main.streamed.skeleton.clone(),
        load.modules.iter().map(|(k, u)| (k.clone(), u.streamed.skeleton.clone())).collect(),
    )
}

fn require_main(skeleton: &ast::Program, path: &str) -> Result<(), error::MoroError> {
    if !skeleton.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
    Ok(())
}

fn chunk_fn_name(toks: &[token::Token]) -> Option<String> {
    let mut it = toks.iter();
    while let Some(t) = it.next() {
        match &t.kind {
            token::TokenKind::Fn => {
                if let Some(token::Token { kind: token::TokenKind::Ident(s), .. }) = it.next() { return Some(s.clone()); }
                return None;
            }
            token::TokenKind::Pub => continue,
            _ => return None,
        }
    }
    None
}

fn find_origin_chunk(
    method: &str,
    base_names: &[String],
    skel: &ast::Program,
    method_chunks: &[Vec<Vec<token::Token>>],
    visited: &mut HashSet<String>,
) -> Option<Vec<token::Token>> {
    for bn in base_names {
        if !visited.insert(bn.clone()) { continue; }
        let Some(idx) = skel.structs.iter().position(|s| &s.name == bn) else { continue };
        if let Some(chunks) = method_chunks.get(idx) {
            for chunk in chunks {
                if chunk_fn_name(chunk).as_deref() == Some(method) { return Some(chunk.clone()); }
            }
        }
        let sub_bases = skel.structs[idx].bases.clone();
        if let Some(tok) = find_origin_chunk(method, &sub_bases, skel, method_chunks, visited) { return Some(tok); }
    }
    None
}

/// Inherited-method jobs for one streamed unit: (derived type name, chunk
/// tokens of the origin base method) for every method the skeleton gained
/// through base expansion that is not defined by an own chunk.
fn inherited_method_jobs(unit: &StreamUnit) -> Vec<(String, Vec<token::Token>)> {
    let skel = &unit.streamed.skeleton;
    let method_chunks = &unit.streamed.struct_method_chunks;
    let mut jobs = Vec::new();
    for (si, s) in skel.structs.iter().enumerate() {
        if s.bases.is_empty() { continue; }
        let empty: Vec<Vec<token::Token>> = Vec::new();
        let own_chunks = method_chunks.get(si).unwrap_or(&empty);
        let own_names: HashSet<String> = own_chunks.iter().filter_map(|c| chunk_fn_name(c)).collect();
        for m in &s.methods {
            if own_names.contains(&m.name) { continue; }
            let mut visited = HashSet::new();
            if let Some(tok) = find_origin_chunk(&m.name, &s.bases.clone(), skel, method_chunks, &mut visited) {
                jobs.push((s.name.clone(), tok));
            }
        }
    }
    jobs
}

fn full_program(unit: &StreamUnit) -> Result<ast::Program, error::MoroError> {
    let mut prog = unit.streamed.skeleton.clone();
    let mut fns = Vec::new();
    for chunk in &unit.streamed.fn_chunks {
        fns.push(parser::parse_fn_chunk(chunk, &unit.path, false, None)?);
    }
    prog.functions = fns;
    for (s, chunks) in prog.structs.iter_mut().zip(&unit.streamed.struct_method_chunks) {
        let name = s.name.clone();
        let mut methods = Vec::new();
        for chunk in chunks {
            methods.push(parser::parse_fn_chunk(chunk, &unit.path, true, Some(&name))?);
        }
        s.methods = methods;
    }
    for (im, chunks) in prog.impls.iter_mut().zip(&unit.streamed.impl_method_chunks) {
        let name = im.name.clone();
        let mut methods = Vec::new();
        for chunk in chunks {
            methods.push(parser::parse_fn_chunk(chunk, &unit.path, true, Some(&name))?);
        }
        im.methods = methods;
    }
    // Skeleton methods were flattened, but the chunk fill above replaced
    // them with own-chunk methods only: recompute inherited copies (with
    // real bodies from the bases' chunk fills) without touching fields.
    let enum_names: Vec<String> = prog.enums.iter().map(|e| e.name.clone()).collect();
    parser::expand_struct_bases(&mut prog.structs, &enum_names, &unit.path, false)?;
    Ok(prog)
}

fn check_unit_streaming(unit: &StreamUnit, full_prog: &ast::Program, full_modules: &HashMap<String, ast::Program>) -> Result<(), error::MoroError> {
    let ctx = typecheck::build_ctx(full_prog, &unit.path, full_modules)?;
    for chunk in &unit.streamed.fn_chunks {
        let f = parser::parse_fn_chunk(chunk, &unit.path, false, None)?;
        typecheck::check_one_function(&f, &ctx, None, &[])?;
    }
    for (s, chunks) in unit.streamed.skeleton.structs.iter().zip(&unit.streamed.struct_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&s.name))?;
            typecheck::check_one_function(&f, &ctx, Some(&s.name), &s.type_params)?;
        }
    }
    for (im, chunks) in unit.streamed.skeleton.impls.iter().zip(&unit.streamed.impl_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&im.name))?;
            typecheck::check_one_function(&f, &ctx, Some(&im.name), &im.type_params)?;
        }
    }
    Ok(())
}

fn check_streaming(load: &StreamingLoad) -> Result<(), error::MoroError> {
    let mut full_modules: HashMap<String, ast::Program> = HashMap::new();
    for (k, u) in &load.modules {
        full_modules.insert(k.clone(), full_program(u)?);
    }
    let full_main = full_program(&load.main)?;
    let mut mod_paths: Vec<String> = load.modules.keys().cloned().collect();
    mod_paths.sort();
    for mpath in &mod_paths {
        if let Some(unit) = load.modules.get(mpath) {
            let fp = full_modules.get(mpath).ok_or_else(|| error::MoroError::runtime(format!("missing module {}", mpath)))?;
            check_unit_streaming(unit, fp, &full_modules)?;
        }
    }
    check_unit_streaming(&load.main, &full_main, &full_modules)
}

fn compile_streaming(load: &StreamingLoad, main_skel: &ast::Program, mod_skels: &HashMap<String, ast::Program>) -> Result<bytecode::BcProgram, error::MoroError> {
    let mut c = bytecode::BcCompiler::new(main_skel, mod_skels, &load.main.path);
    let main = &load.main;
    for chunk in &main.streamed.fn_chunks {
        let f = parser::parse_fn_chunk(chunk, &main.path, false, None)?;
        c.main_fn(&f)?;
    }
    for (s, chunks) in main.streamed.skeleton.structs.iter().zip(&main.streamed.struct_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&s.name))?;
            c.main_method(&f, &s.name)?;
        }
    }
    for (im, chunks) in main.streamed.skeleton.impls.iter().zip(&main.streamed.impl_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&im.name))?;
            c.main_method(&f, &im.name)?;
        }
    }
    for (derived, chunk) in inherited_method_jobs(main) {
        let f = parser::parse_fn_chunk(&chunk, &main.path, true, Some(&derived))?;
        c.main_method(&f, &derived)?;
    }
    let mut mod_paths: Vec<String> = load.modules.keys().cloned().collect();
    mod_paths.sort();
    for mpath in &mod_paths {
        let unit = match load.modules.get(mpath) { Some(u) => u, None => continue };
        for chunk in &unit.streamed.fn_chunks {
            let f = parser::parse_fn_chunk(chunk, &unit.path, false, None)?;
            c.module_fn(mpath, &f)?;
        }
        for (s, chunks) in unit.streamed.skeleton.structs.iter().zip(&unit.streamed.struct_method_chunks) {
            for chunk in chunks {
                let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&s.name))?;
                c.module_method(mpath, &f, &s.name)?;
            }
        }
        for (im, chunks) in unit.streamed.skeleton.impls.iter().zip(&unit.streamed.impl_method_chunks) {
            for chunk in chunks {
                let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&im.name))?;
                c.module_method(mpath, &f, &im.name)?;
            }
        }
        for (derived, chunk) in inherited_method_jobs(unit) {
            let f = parser::parse_fn_chunk(&chunk, &unit.path, true, Some(&derived))?;
            c.module_method(mpath, &f, &derived)?;
        }
    }
    Ok(c.finish())
}

fn c_code_streaming(load: &StreamingLoad, main_skel: &ast::Program, mod_skels: &HashMap<String, ast::Program>) -> Result<String, error::MoroError> {
    let mut g = codegen_c::CStreaming::new(&load.main.path, mod_skels, main_skel);
    g.collect_skeletons()?;
    let main = &load.main;
    for chunk in &main.streamed.fn_chunks {
        let f = parser::parse_fn_chunk(chunk, &main.path, false, None)?;
        g.main_fn(&f)?;
    }
    for (s, chunks) in main.streamed.skeleton.structs.iter().zip(&main.streamed.struct_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&s.name))?;
            g.main_method(&f, &s.name)?;
        }
    }
    for (im, chunks) in main.streamed.skeleton.impls.iter().zip(&main.streamed.impl_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&im.name))?;
            g.main_method(&f, &im.name)?;
        }
    }
    for (derived, chunk) in inherited_method_jobs(main) {
        let f = parser::parse_fn_chunk(&chunk, &main.path, true, Some(&derived))?;
        g.main_method(&f, &derived)?;
    }
    let mut mod_paths: Vec<String> = load.modules.keys().cloned().collect();
    mod_paths.sort();
    for mpath in &mod_paths {
        let unit = match load.modules.get(mpath) { Some(u) => u, None => continue };
        for chunk in &unit.streamed.fn_chunks {
            let f = parser::parse_fn_chunk(chunk, &unit.path, false, None)?;
            g.module_fn(mpath, &f)?;
        }
        for (s, chunks) in unit.streamed.skeleton.structs.iter().zip(&unit.streamed.struct_method_chunks) {
            for chunk in chunks {
                let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&s.name))?;
                g.module_method(mpath, &f, &s.name)?;
            }
        }
        for (im, chunks) in unit.streamed.skeleton.impls.iter().zip(&unit.streamed.impl_method_chunks) {
            for chunk in chunks {
                let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&im.name))?;
                g.module_method(mpath, &f, &im.name)?;
            }
        }
        for (derived, chunk) in inherited_method_jobs(unit) {
            let f = parser::parse_fn_chunk(&chunk, &unit.path, true, Some(&derived))?;
            g.module_method(mpath, &f, &derived)?;
        }
    }
    Ok(g.finish())
}

fn build_interpreter_streaming(load: &StreamingLoad, program_args: &[String]) -> Result<interpreter::Interpreter, error::MoroError> {
    let mut interp = interpreter::prepare_empty(&load.main.path, program_args);
    let main = &load.main;
    for chunk in &main.streamed.fn_chunks {
        let f = parser::parse_fn_chunk(chunk, &main.path, false, None)?;
        interp.register_fn(f);
    }
    for (s, chunks) in main.streamed.skeleton.structs.iter().zip(&main.streamed.struct_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&s.name))?;
            interp.register_method(&s.name.clone(), f);
        }
    }
    for (im, chunks) in main.streamed.skeleton.impls.iter().zip(&main.streamed.impl_method_chunks) {
        for chunk in chunks {
            let f = parser::parse_fn_chunk(chunk, &main.path, true, Some(&im.name))?;
            interp.register_method(&im.name.clone(), f);
        }
    }
    for (derived, chunk) in inherited_method_jobs(main) {
        let f = parser::parse_fn_chunk(&chunk, &main.path, true, Some(&derived))?;
        interp.register_method(&derived, f);
    }
    // Inherited copies for module-local derived types (plain name + origin).
    for unit in load.modules.values() {
        let origin = interpreter::module_origin_token(&unit.path);
        for (derived, chunk) in inherited_method_jobs(unit) {
            let f = parser::parse_fn_chunk(&chunk, &unit.path, true, Some(&derived))?;
            let mname = f.name.clone();
            interp.register_method_as_plain_with_origin(&derived, &mname, f, origin.clone());
        }
    }
    // Register aliases for every importing unit (main and each module), so
    // nested imports (a module importing another module) resolve in the
    // interpreter just like in the VM/C backends. Main first, then modules
    // in sorted-path order for determinism.
    let mut importers: Vec<(&str, &Vec<ast::ImportDecl>)> = vec![(&main.path, &main.streamed.skeleton.imports)];
    let mut mod_keys: Vec<&String> = load.modules.keys().collect();
    mod_keys.sort();
    for k in mod_keys {
        if let Some(u) = load.modules.get(k) {
            importers.push((&u.path, &u.streamed.skeleton.imports));
        }
    }
    for (imp_path, imports) in &importers {
        let base_dir = Path::new(imp_path).parent().unwrap_or(Path::new("."));
        let caller_token = if *imp_path == main.path.as_str() { String::new() } else { interpreter::module_origin_token(imp_path) };
        for imp in imports.iter() {
        if let Some(alias) = &imp.alias {
            let key = resolve_import_path(&imp.path, base_dir).to_string_lossy().to_string();
            if let Some(unit) = load.modules.get(&key) {
                let token = interpreter::module_origin_token(&key);
                let mut aliases = vec![alias.clone()];
                let stem = interpreter::module_stem_alias(&key);
                if !aliases.contains(&stem) { aliases.push(stem); }
                for (_skf, chunk) in unit.streamed.skeleton.functions.iter().zip(&unit.streamed.fn_chunks) {
                    let f = parser::parse_fn_chunk(chunk, &unit.path, false, None)?;
                    interp.register_fn_qualified_aliases(&caller_token, &aliases, &key, f);
                }
                for (s, chunks) in unit.streamed.skeleton.structs.iter().zip(&unit.streamed.struct_method_chunks) {
                    if s.is_pub {
                        let qname = format!("{}::{}", alias, s.name);
                        // Skeleton methods may include inherited copies, so
                        // iterate own chunks directly (names from the chunk).
                        for chunk in chunks {
                            let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&s.name))?;
                            let mname = f.name.clone();
                            interp.register_method_as_plain_with_origin(&s.name, &mname, f.clone(), token.clone());
                            interp.register_method_as_with_origin(&qname, &mname, f, token.clone());
                        }
                        for (derived, chunk) in inherited_method_jobs(unit) {
                            if derived != s.name { continue; }
                            let f = parser::parse_fn_chunk(&chunk, &unit.path, true, Some(&derived))?;
                            let mname = f.name.clone();
                            interp.register_method_as_plain_with_origin(&s.name, &mname, f.clone(), token.clone());
                            interp.register_method_as_with_origin(&qname, &mname, f, token.clone());
                        }
                        for (im, ichunks) in unit.streamed.skeleton.impls.iter().zip(&unit.streamed.impl_method_chunks) {
                            if im.name == s.name {
                                for (mf, chunk) in im.methods.iter().zip(ichunks) {
                                    let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&im.name))?;
                                    interp.register_method_as_plain_with_origin(&im.name, &mf.name.clone(), f.clone(), token.clone());
                                    interp.register_method_as_with_origin(&qname, &mf.name.clone(), f, token.clone());
                                }
                            }
                        }
                    }
                }
                for e in &unit.streamed.skeleton.enums {
                    if e.is_pub {
                        let qname = format!("{}::{}", alias, e.name);
                        for (im, ichunks) in unit.streamed.skeleton.impls.iter().zip(&unit.streamed.impl_method_chunks) {
                            if im.name == e.name {
                                for (mf, chunk) in im.methods.iter().zip(ichunks) {
                                    let f = parser::parse_fn_chunk(chunk, &unit.path, true, Some(&e.name))?;
                                    interp.register_method_as_plain_with_origin(&e.name, &mf.name.clone(), f.clone(), token.clone());
                                    interp.register_method_as_with_origin(&qname, &mf.name.clone(), f, token.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        }
    }
    // Plain sibling names (unambiguous module functions) for module-internal calls.
    {
        let main_fn_names: std::collections::HashSet<String> = load.main.streamed.skeleton.functions.iter().map(|f| f.name.clone()).collect();
        let mut plain_count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for unit in load.modules.values() {
            for skf in &unit.streamed.skeleton.functions { *plain_count.entry(skf.name.clone()).or_insert(0) += 1; }
        }
        for (unit_key, unit) in load.modules.iter() {
            let plain_origin = interpreter::module_origin_token(unit_key);
            for (skf, chunk) in unit.streamed.skeleton.functions.iter().zip(&unit.streamed.fn_chunks) {
                let is_builtin = matches!(skf.name.as_str(), "print" | "len" | "clone" | "push" | "pop" | "is_some" | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "ok_or" | "unwrap" | "expect" | "read_file" | "write_file" | "file_exists" | "args" | "env_get" | "read_line" | "exit" | "panic" | "assert" | "abs" | "min" | "max" | "clamp" | "sign" | "pow" | "to_string" | "contains" | "starts_with" | "ends_with" | "trim" | "replace" | "split" | "join" | "char_at" | "substring" | "index_of" | "parse_int" | "map_new" | "map_insert" | "map_get" | "map_contains" | "map_remove" | "sort" | "sqrt" | "Some" | "None" | "Ok" | "Err" | "parse_float" | "is_empty" | "map_keys" | "map_values" | "reverse");
                if plain_count.get(&skf.name) == Some(&1) && !main_fn_names.contains(&skf.name) && !is_builtin {
                    let f = parser::parse_fn_chunk(chunk, &unit.path, false, None)?;
                    interp.register_fn_with_origin(f, plain_origin.clone());
                }
            }
        }
    }
    Ok(interp)
}

fn resolve_import_path(import_path: &str, base_dir: &Path) -> PathBuf {
    let p = Path::new(import_path);
    if p.is_absolute() { p.to_path_buf() } else { base_dir.join(p) }
}

fn source_hash(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytecode::BC_VERSION.hash(&mut h);
    env!("CARGO_PKG_VERSION").hash(&mut h);
    h.write(bytes);
    h.finish()
}

fn cache_paths(main_hash: u64) -> Option<(PathBuf, PathBuf)> {
    if std::env::var_os("MORO_NO_CACHE").is_some() {
        return None;
    }
    let dir = std::env::temp_dir().join("moro-cache");
    fs::create_dir_all(&dir).ok()?;
    Some((dir.join(format!("{main_hash:x}.morobc")), dir.join(format!("{main_hash:x}.deps"))))
}

fn cache_lookup(bc_path: &Path, deps_path: &Path) -> Option<bytecode::BcProgram> {
    let meta = fs::read_to_string(deps_path).ok()?;
    for line in meta.lines() {
        let (path, hash) = line.split_once('\t')?;
        let want: u64 = hash.parse().ok()?;
        if source_hash(fs::read(path).ok()?.as_slice()) != want {
            return None;
        }
    }
    bytecode::load_bc(&bc_path.to_string_lossy()).ok()
}

fn cache_store(main_hash: u64, bc: &bytecode::BcProgram, deps: &[(PathBuf, String)]) {
    let Some((bc_path, deps_path)) = cache_paths(main_hash) else { return; };
    if bytecode::save_bc(bc, &bc_path.to_string_lossy()).is_ok() {
        let mut meta = String::new();
        for (p, s) in deps {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            meta.push_str(&format!("{}\t{}\n", canon.to_string_lossy(), source_hash(s.as_bytes())));
        }
        let _ = fs::write(&deps_path, meta);
    }
}

pub fn repl() -> Result<(), error::MoroError> {
    with_big_stack(repl_inner)
}

fn brace_depth(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut prev = '\0';
    for c in s.chars() {
        if in_str {
            if prev != '\\' && c == '"' { in_str = false; }
        } else if c == '"' {
            in_str = true;
        } else if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        }
        prev = c;
    }
    depth
}

fn repl_inner() -> Result<(), error::MoroError> {
    use std::io::{BufRead, IsTerminal, Write};
    let stdin = std::io::stdin();
    let interactive = stdin.is_terminal();
    let mut reader = stdin.lock();
    let mut decls = String::new();
    let mut prev_stmts = String::new();
    let mut session: Option<interpreter::Session> = None;
    let empty_modules: HashMap<String, ast::Program> = HashMap::new();
    loop {
        if interactive {
            print!("» ");
            let _ = std::io::stdout().flush();
        }
        let mut chunk = String::new();
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
            chunk.push_str(&line);
            if brace_depth(&chunk) <= 0 { break; }
        }
        let trimmed = chunk.trim();
        if trimmed.is_empty() { continue; }
        if trimmed == "exit" || trimmed == "quit" { break; }
        // declaration chunk? validate against accumulated decls + stub main
        let decl_candidate = format!("{decls}\n{chunk}\nfn main() {{}}\n");
        let decl_prog = parse_loaded(&decl_candidate, "<repl>");
        let is_decl = matches!(&decl_prog, Ok(p) if !p.structs.is_empty() || !p.impls.is_empty() || p.functions.iter().any(|f| f.name != "main"));
        if is_decl {
            let prog = decl_prog.unwrap();
            match typecheck::check_with_modules(&prog, "<repl>", &empty_modules) {
                Ok(()) => {
                    decls.push_str(&chunk);
                    decls.push('\n');
                    match &mut session {
                        Some(s) => s.refresh(&prog, "<repl>", &empty_modules),
                        None => session = Some(interpreter::Session::new(&prog, "<repl>", &empty_modules)),
                    }
                }
                Err(e) => eprintln!("{e}"),
            }
            continue;
        }
        // statement chunk: validate decls + previous stmts + chunk inside main
        let full = format!("{decls}\nfn main() {{\n{prev_stmts}{chunk}\n}}\n");
        let prog = match parse_loaded(&full, "<repl>") {
            Ok(p) => p,
            Err(e) => { eprintln!("{e}"); continue; }
        };
        if let Err(e) = typecheck::check_with_modules(&prog, "<repl>", &empty_modules) {
            eprintln!("{e}");
            continue;
        }
        if session.is_none() {
            session = Some(interpreter::Session::new(&prog, "<repl>", &empty_modules));
        }
        let chunk_src = format!("fn main() {{\n{chunk}\n}}\n");
        let cprog = match parse_loaded(&chunk_src, "<repl>") {
            Ok(p) => p,
            Err(e) => { eprintln!("{e}"); continue; }
        };
        let sess = session.as_mut().unwrap();
        let result = match cprog.functions.iter().find(|f| f.name == "main") {
            Some(mf) => sess.exec_stmts(&mf.body.stmts),
            None => Ok(None),
        };
        match result {
            Ok(Some(v)) => {
                if !matches!(v, interpreter::Value::Unit) { println!("{v}"); }
            }
            Ok(None) => {}
            Err(e) => { eprintln!("{e}"); continue; }
        }
        let chunk_trimmed = chunk.trim_end();
        prev_stmts.push_str(chunk_trimmed);
        if !chunk_trimmed.ends_with(';') && !chunk_trimmed.ends_with('}') {
            prev_stmts.push(';');
        }
        prev_stmts.push('\n');
    }
    Ok(())
}


pub fn build(source: &str, path: &str, out: &str) -> Result<(), error::MoroError> {
    let load = load_streaming(source, path)?;
    let (main_skel, mod_skels) = skeleton_maps(&load);
    let dep_sources = &load.dep_sources;
    check_streaming(&load)?;
    require_main(&main_skel, path)?;
    // Up-to-date check: if the output exe is newer than the main file, every
    // transitive dependency, and this compiler binary itself, skip gcc.
    {
        let mtime = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        // gcc on Windows appends .exe to the -o name when missing.
        let out_actual = [PathBuf::from(out), PathBuf::from(format!("{out}.exe"))]
            .into_iter()
            .find(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from(out));
        if let Some(out_mtime) = mtime(&out_actual) {
            let mut fresh = mtime(Path::new(path)).is_some_and(|t| out_mtime >= t);
            if fresh {
                for (dep, _) in dep_sources.iter() {
                    if !mtime(dep).is_some_and(|t| out_mtime >= t) { fresh = false; break; }
                }
            }
            if fresh {
                fresh = std::env::current_exe().ok().and_then(|e| mtime(&e)).is_none_or(|t| out_mtime >= t);
            }
            if fresh { return Ok(()); }
        }
    }
    let c_code = c_code_streaming(&load, &main_skel, &mod_skels)?;
    let c_path = std::env::temp_dir().join(format!("moro_build_{}.c", std::process::id()));
    fs::write(&c_path, c_code).map_err(|e| error::MoroError::runtime(format!("cannot write temp C file: {}", e)))?;
    let status = std::process::Command::new("gcc")
        .arg("-O2")
        .arg("-fwrapv") // Moro integer overflow wraps (matches interp/VM); -fwrapv makes signed overflow defined instead of UB.
        .arg("-std=gnu11")
        .arg("-pthread")
        .arg("-o")
        .arg(out)
        .arg(&c_path)
        .arg("-lm")
        .status()
        .map_err(|e| error::MoroError::runtime(format!("failed to run gcc: {}. Moro build requires gcc with GNU C extensions (MinGW/gcc in PATH).", e)))?;
    let _ = fs::remove_file(&c_path);
    if !status.success() {
        return Err(error::MoroError::runtime(format!("gcc failed with status {}", status)));
    }
    Ok(())
}

pub fn run_bytecode(source: &str, path: &str) -> Result<(), error::MoroError> {
    run_bytecode_with_args(source, path, &[])
}

pub fn run_bytecode_with_args(source: &str, path: &str, program_args: &[String]) -> Result<(), error::MoroError> {
    let main_hash = {
        // Include the canonical main-file path in the key: identical main
        // sources in different directories may import different modules.
        let canon = std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string());
        let mut key = canon.into_bytes();
        key.push(b'\n');
        key.extend_from_slice(source.as_bytes());
        source_hash(&key)
    };
    if let Some((bc_path, deps_path)) = cache_paths(main_hash)
        && let Some(bc) = cache_lookup(&bc_path, &deps_path)
    {
        with_big_stack(|| bytecode::run_bc(&bc, program_args))?;
        return Ok(());
    }
    let load = load_streaming(source, path)?;
    let (main_skel, mod_skels) = skeleton_maps(&load);
    check_streaming(&load)?;
    require_main(&main_skel, path)?;
    let bc = compile_streaming(&load, &main_skel, &mod_skels)?;
    cache_store(main_hash, &bc, &load.dep_sources);

    with_big_stack(|| bytecode::run_bc(&bc, program_args))?;
    Ok(())
}

pub fn build_bytecode(source: &str, path: &str, out: &str) -> Result<(), error::MoroError> {
    let load = load_streaming(source, path)?;
    let (main_skel, mod_skels) = skeleton_maps(&load);
    check_streaming(&load)?;
    require_main(&main_skel, path)?;
    let bc = compile_streaming(&load, &main_skel, &mod_skels)?;
    bytecode::save_bc(&bc, out)?;
    Ok(())
}

pub fn run_bytecode_file(path: &str) -> Result<(), error::MoroError> {
    run_bytecode_file_with_args(path, &[])
}

pub fn run_bytecode_file_with_args(path: &str, program_args: &[String]) -> Result<(), error::MoroError> {
    let bc = bytecode::load_bc(path)?;
    with_big_stack(|| bytecode::run_bc(&bc, program_args))?;
    Ok(())
}
