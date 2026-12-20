//! Source formatter for `moro fmt`.
//!
//! Works on the raw source text (not lexer tokens) so literal forms
//! (`0xFF`, `1_000`, floats), string contents and comments are preserved
//! verbatim. Formatting is idempotent: formatting formatted output is a
//! no-op.

#[derive(Debug, Clone)]
enum Tok {
    Word(String),
    Str(String),
    LineComment(String),
    BlockComment(String),
    Sym(String),
}

const MULTI: &[&str] = &[
    "..=", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "->", "=>", "..",
];

const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "if", "else", "while", "loop", "for", "in", "return", "break",
    "continue", "struct", "class", "impl", "match", "import", "as", "pub", "self",
];

fn scan_string(chars: &[char], i: &mut usize, fstring: bool) {
    // chars[*i] == '"'
    *i += 1;
    let mut depth = 0usize;
    while *i < chars.len() {
        let c = chars[*i];
        if c == '\\' {
            *i += 2;
            continue;
        }
        if c == '"' && depth == 0 {
            *i += 1;
            return;
        }
        if fstring && c == '"' && depth > 0 {
            // Nested string inside an interpolation expression.
            *i += 1;
            while *i < chars.len() {
                let d = chars[*i];
                if d == '\\' {
                    *i += 2;
                    continue;
                }
                *i += 1;
                if d == '"' {
                    break;
                }
            }
            continue;
        }
        if fstring && c == '{' {
            depth += 1;
        } else if fstring && c == '}' && depth > 0 {
            depth -= 1;
        }
        *i += 1;
    }
}

fn scan(source: &str) -> Vec<Tok> {
    let chars: Vec<char> = source.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect::<String>().trim_end().to_string();
            toks.push(Tok::LineComment(text));
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            toks.push(Tok::BlockComment(chars[start..i].iter().collect()));
            continue;
        }
        if c == '"' {
            let start = i;
            scan_string(&chars, &mut i, false);
            toks.push(Tok::Str(chars[start..i].iter().collect()));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if chars[start..i] == ['f'] && i < chars.len() && chars[i] == '"' {
                scan_string(&chars, &mut i, true);
                toks.push(Tok::Str(chars[start..i].iter().collect()));
            } else {
                toks.push(Tok::Word(chars[start..i].iter().collect()));
            }
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() {
                let d = chars[i];
                if d.is_alphanumeric()
                    || d == '_'
                    || (d == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
                {
                    i += 1;
                } else {
                    break;
                }
            }
            toks.push(Tok::Word(chars[start..i].iter().collect()));
            continue;
        }
        let mut matched = false;
        for m in MULTI {
            let mc: Vec<char> = m.chars().collect();
            if i + mc.len() <= chars.len() && chars[i..i + mc.len()] == mc[..] {
                toks.push(Tok::Sym((*m).to_string()));
                i += mc.len();
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        toks.push(Tok::Sym(c.to_string()));
        i += 1;
    }
    toks
}

#[derive(Debug, Clone, PartialEq)]
enum Prev {
    None,
    Word(String),
    Str,
    Sym(String),
}

impl Prev {
    fn as_sym(&self) -> Option<&str> {
        match self {
            Prev::Sym(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

fn is_unary_context(prev: &Prev) -> bool {
    match prev {
        Prev::None => true,
        Prev::Sym(s) => matches!(
            s.as_str(),
            "(" | "[" | "," | "=" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "+="
                | "-=" | "*=" | "/=" | "%=" | "->" | "=>" | ":" | ";" | "{" | "?"
        ),
        Prev::Word(w) => matches!(w.as_str(), "return" | "if" | "while" | "for" | "match"),
        Prev::Str => false,
    }
}

fn is_unary(prev: &Prev, prev2: &Prev) -> bool {
    match prev {
        Prev::Sym(s) if s == "-" || s == "!" => is_unary_context(prev2),
        _ => false,
    }
}

fn space_before(prev: &Prev, prev2: &Prev, cur: &Tok) -> bool {
    if matches!(prev, Prev::None) {
        return false;
    }
    // No space after these.
    if let Some(s) = prev.as_sym() {
        if matches!(s, "." | ".." | "..=" | "(" | "[") {
            return false;
        }
        if (s == "-" || s == "!") && is_unary(prev, prev2) {
            return false;
        }
        if s == ":" {
            // Second half of a `::` pair: no space before it.
            if matches!(cur, Tok::Sym(c) if c == ":") {
                return false;
            }
            // After `::`: no space. After single colon: one space.
            return !matches!(prev2, Prev::Sym(s2) if s2 == ":");
        }
    }
    match cur {
        Tok::Sym(s) => {
            if matches!(s.as_str(), "," | ";" | ")" | "]" | "." | ".." | "..=" | "?" | ":") {
                return false;
            }
            if s == "(" {
                return match prev {
                    Prev::Word(w) => KEYWORDS.contains(&w.as_str()),
                    Prev::Sym(s2) => !matches!(s2.as_str(), ")" | "]"),
                    Prev::Str => false,
                    Prev::None => false,
                };
            }
            if s == "[" {
                return match prev {
                    Prev::Word(w) => KEYWORDS.contains(&w.as_str()),
                    Prev::Sym(s2) => !matches!(s2.as_str(), ")" | "]"),
                    Prev::Str => false,
                    Prev::None => false,
                };
            }
            if s == "-" || s == "!" {
                if is_unary_context(prev) {
                    return !matches!(prev, Prev::Sym(s2) if s2 == "(" || s2 == "[");
                }
                return true;
            }
            true
        }
        _ => true,
    }
}

struct Formatter {
    out: String,
    depth: usize,
    at_line_start: bool,
    prev: Prev,
    prev2: Prev,
}

impl Formatter {
    fn new() -> Self {
        Formatter {
            out: String::new(),
            depth: 0,
            at_line_start: true,
            prev: Prev::None,
            prev2: Prev::None,
        }
    }

    fn ensure_newline(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.at_line_start = true;
    }

    fn set_prev(&mut self, p: Prev) {
        self.prev2 = std::mem::replace(&mut self.prev, p);
    }

    fn emit(&mut self, text: &str, space: bool) {
        if self.at_line_start {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            for _ in 0..self.depth {
                self.out.push_str("    ");
            }
            self.at_line_start = false;
        } else if space && !self.out.ends_with(' ') && !self.out.ends_with('\n') {
            self.out.push(' ');
        }
        self.out.push_str(text);
    }
}

fn tok_prev(t: &Tok) -> Prev {
    match t {
        Tok::Word(w) => Prev::Word(w.clone()),
        Tok::Str(_) => Prev::Str,
        Tok::LineComment(_) | Tok::BlockComment(_) => Prev::Str,
        Tok::Sym(s) => Prev::Sym(s.clone()),
    }
}

pub fn format_source(source: &str) -> String {
    let toks = scan(source);
    let mut f = Formatter::new();
    let mut idx = 0usize;
    while idx < toks.len() {
        let tok = &toks[idx];
        match tok {
            Tok::LineComment(text) => {
                if f.at_line_start {
                    f.emit(text, false);
                } else {
                    f.emit(text, true);
                }
                f.ensure_newline();
                f.set_prev(Prev::Str);
            }
            Tok::BlockComment(text) => {
                let space = space_before(&f.prev, &f.prev2, tok);
                f.emit(text, space);
                if text.contains('\n') {
                    f.ensure_newline();
                }
                f.set_prev(Prev::Str);
            }
            Tok::Sym(s) if s == "{" => {
                let empty = matches!(toks.get(idx + 1), Some(Tok::Sym(s2)) if s2 == "}");
                if empty {
                    let space = !f.at_line_start
                        && !matches!(f.prev, Prev::Sym(ref s2) if s2 == "(" || s2 == "[");
                    f.emit("{}", space);
                    f.set_prev(Prev::Sym("}".to_string()));
                    idx += 1;
                } else {
                    let space = !f.at_line_start
                        && !matches!(f.prev, Prev::Sym(ref s2) if s2 == "(" || s2 == "[" || s2 == "{");
                    f.emit("{", space);
                    f.depth += 1;
                    f.ensure_newline();
                    f.set_prev(Prev::Sym("{".to_string()));
                }
            }
            Tok::Sym(s) if s == "}" => {
                f.depth = f.depth.saturating_sub(1);
                f.ensure_newline();
                f.emit("}", false);
                f.set_prev(Prev::Sym("}".to_string()));
                let next = toks.get(idx + 1);
                let cont = match next {
                    Some(Tok::Sym(s2)) => matches!(
                        s2.as_str(),
                        ";" | "," | "." | ")" | "]" | "?" | ".." | "..=" | ":"
                    ),
                    Some(Tok::Word(w)) => w == "else",
                    _ => false,
                };
                if !cont {
                    f.ensure_newline();
                }
            }
            Tok::Sym(s) if s == ";" => {
                f.emit(";", false);
                f.set_prev(Prev::Sym(";".to_string()));
                f.ensure_newline();
            }
            _ => {
                let space = space_before(&f.prev, &f.prev2, tok);
                let text = match tok {
                    Tok::Word(w) | Tok::Str(w) => w.clone(),
                    Tok::Sym(s) => s.clone(),
                    Tok::LineComment(t) | Tok::BlockComment(t) => t.clone(),
                };
                f.emit(&text, space);
                let p = tok_prev(tok);
                f.set_prev(p);
            }
        }
        idx += 1;
    }
    let trimmed = f.out.trim_end();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}
