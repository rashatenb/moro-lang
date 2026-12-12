pub mod ast;
pub mod bytecode;
pub mod codegen_c;
pub mod error;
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

pub fn run(source: &str, path: &str) -> Result<(), error::MoroError> {
    run_with_args(source, path, &[])
}

pub fn run_with_args(source: &str, path: &str, program_args: &[String]) -> Result<(), error::MoroError> {
    let program = parse_loaded(source, path)?;
    let modules = load_modules(&program, path)?;
    for (mpath, mprog) in &modules {
        let mmods = load_modules(mprog, mpath)?;
        typecheck::check_with_modules(mprog, mpath, &mmods)?;
    }
    typecheck::check_with_modules(&program, path, &modules)?;
    if !program.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
    with_big_stack(|| interpreter::run_with_modules(&program, path, &modules, program_args))?;
    Ok(())
}

pub fn check(source: &str, path: &str) -> Result<(), error::MoroError> {
    let program = parse_loaded(source, path)?;
    let modules = load_modules(&program, path)?;
    for (mpath, mprog) in &modules {
        let mmods = load_modules(mprog, mpath)?;
        typecheck::check_with_modules(mprog, mpath, &mmods)?;
    }
    typecheck::check_with_modules(&program, path, &modules)?;
    if !program.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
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
    let program = parse_loaded(source, path)?;
    let (modules, dep_sources) = load_modules_with_sources(&program, path)?;
    for (mpath, mprog) in &modules {
        let mmods = load_modules(mprog, mpath)?;
        typecheck::check_with_modules(mprog, mpath, &mmods)?;
    }
    typecheck::check_with_modules(&program, path, &modules)?;
    if !program.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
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
                for (dep, _) in &dep_sources {
                    if !mtime(dep).is_some_and(|t| out_mtime >= t) { fresh = false; break; }
                }
            }
            if fresh {
                fresh = std::env::current_exe().ok().and_then(|e| mtime(&e)).is_none_or(|t| out_mtime >= t);
            }
            if fresh { return Ok(()); }
        }
    }
    let c_code = codegen_c::generate(&program, path, &modules)?;
    let c_path = std::env::temp_dir().join(format!("moro_build_{}.c", std::process::id()));
    fs::write(&c_path, c_code).map_err(|e| error::MoroError::runtime(format!("cannot write temp C file: {}", e)))?;
    let status = std::process::Command::new("gcc")
        .arg("-O2")
        .arg("-std=gnu11")
        .arg("-pthread")
        .arg("-o")
        .arg(out)
        .arg(&c_path)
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
    let program = parse_loaded(source, path)?;
    let (modules, dep_sources) = load_modules_with_sources(&program, path)?;
    for (mpath, mprog) in &modules {
        let mmods = load_modules(mprog, mpath)?;
        typecheck::check_with_modules(mprog, mpath, &mmods)?;
    }
    typecheck::check_with_modules(&program, path, &modules)?;
    if !program.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
    let bc = bytecode::compile_program(&program, path, &modules)?;
    cache_store(main_hash, &bc, &dep_sources);
    with_big_stack(|| bytecode::run_bc(&bc, program_args))?;
    Ok(())
}

pub fn build_bytecode(source: &str, path: &str, out: &str) -> Result<(), error::MoroError> {
    let program = parse_loaded(source, path)?;
    let modules = load_modules(&program, path)?;
    for (mpath, mprog) in &modules {
        let mmods = load_modules(mprog, mpath)?;
        typecheck::check_with_modules(mprog, mpath, &mmods)?;
    }
    typecheck::check_with_modules(&program, path, &modules)?;
    if !program.functions.iter().any(|f| f.name == "main") {
        return Err(error::MoroError::type_err("missing 'main' function", Some(error::Span::new(path, 1, 1))));
    }
    let bc = bytecode::compile_program(&program, path, &modules)?;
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
