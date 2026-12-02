pub mod ast;
pub mod error;
pub mod interpreter;
pub mod lexer;
pub mod parser;
pub mod token;
pub mod typecheck;

pub fn run(source: &str, path: &str) -> Result<(), error::MoroError> {
    let tokens = lexer::lex(source, path)?;
    let program = parser::parse(&tokens, path)?;
    typecheck::check(&program, path)?;
    interpreter::run(&program, path)?;
    Ok(())
}

pub fn check(source: &str, path: &str) -> Result<(), error::MoroError> {
    let tokens = lexer::lex(source, path)?;
    let program = parser::parse(&tokens, path)?;
    typecheck::check(&program, path)?;
    Ok(())
}
