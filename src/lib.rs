pub mod ast;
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
    interpreter::run_with_modules(&program, path, &modules)?;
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
