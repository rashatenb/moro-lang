use std::fmt;

#[derive(Debug, Clone)]
pub struct Span {
    pub path: String,
    pub line: usize,
    pub col: usize,
}

impl Span {
    pub fn new(path: impl Into<String>, line: usize, col: usize) -> Self {
        Self { path: path.into(), line, col }
    }
}

#[derive(Debug)]
pub struct MoroError {
    pub kind: String,
    pub message: String,
    pub span: Option<Span>,
}

impl MoroError {
    pub fn lex(message: impl Into<String>, span: Span) -> Self {
        Self { kind: "LexError".into(), message: message.into(), span: Some(span) }
    }
    pub fn parse(message: impl Into<String>, span: Span) -> Self {
        Self { kind: "ParseError".into(), message: message.into(), span: Some(span) }
    }
    pub fn runtime(message: impl Into<String>) -> Self {
        Self { kind: "RuntimeError".into(), message: message.into(), span: None }
    }
    pub fn runtime_at(message: impl Into<String>, span: Span) -> Self {
        Self { kind: "RuntimeError".into(), message: message.into(), span: Some(span) }
    }
    pub fn type_err(message: impl Into<String>, span: Option<Span>) -> Self {
        Self { kind: "TypeError".into(), message: message.into(), span }
    }
}

impl fmt::Display for MoroError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.span {
            Some(s) => write!(f, "{}:{}:{}: {}: {}", s.path, s.line, s.col, self.kind, self.message),
            None => write!(f, "{}: {}", self.kind, self.message),
        }
    }
}

impl std::error::Error for MoroError {}
