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
use std::fs;
use std::path::{Path, PathBuf};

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
    interpreter::run_with_modules(&program, path, &modules, program_args)?;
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

fn load_modules(program: &ast::Program, base_path: &str) -> Result<HashMap<String, ast::Program>, error::MoroError> {
    let mut modules = HashMap::new();
    let mut visiting = HashSet::new();
    let base_dir = Path::new(base_path).parent().unwrap_or(Path::new("."));
    for imp in &program.imports {
        load_module_recursive(&imp.path, base_dir, &mut modules, &mut visiting)?;
    }
    Ok(modules)
}

fn load_module_recursive(import_path: &str, base_dir: &Path, modules: &mut HashMap<String, ast::Program>, visiting: &mut HashSet<PathBuf>) -> Result<(), error::MoroError> {
    let resolved = resolve_import_path(import_path, base_dir);
    let key = resolved.to_string_lossy().to_string();
    if modules.contains_key(&key) { return Ok(()); }
    let canon = resolved.canonicalize().unwrap_or(resolved.clone());
    if !visiting.insert(canon.clone()) {
        return Err(error::MoroError::type_err(format!("cyclic import: {}", import_path), None));
    }
    let source = fs::read_to_string(&resolved).map_err(|e| error::MoroError::runtime(format!("cannot read import '{}': {}", import_path, e)))?;
    let program = parse_loaded(&source, &key)?;
    let mod_dir = resolved.parent().unwrap_or(Path::new("."));
    for imp in &program.imports {
        load_module_recursive(&imp.path, mod_dir, modules, visiting)?;
    }
    visiting.remove(&canon);
    modules.insert(key, program);
    Ok(())
}

fn resolve_import_path(import_path: &str, base_dir: &Path) -> PathBuf {
    let p = Path::new(import_path);
    if p.is_absolute() { p.to_path_buf() } else { base_dir.join(p) }
}

pub fn build(source: &str, path: &str, out: &str) -> Result<(), error::MoroError> {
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
    let c_code = codegen_c::generate(&program, path, &modules)?;
    let c_path = std::env::temp_dir().join(format!("moro_build_{}.c", std::process::id()));
    fs::write(&c_path, c_code).map_err(|e| error::MoroError::runtime(format!("cannot write temp C file: {}", e)))?;
    let status = std::process::Command::new("gcc")
        .arg("-O2")
        .arg("-std=gnu11")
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
    bytecode::run_bc(&bc, program_args)?;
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
    bytecode::run_bc(&bc, program_args)?;
    Ok(())
}
