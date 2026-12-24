use crate::error::{MoroError, Span};
use crate::token::{InterpPart, Token, TokenKind};

fn lex_escape(chars: &[char], i: &mut usize, col: &mut usize, path: &str, line: usize, start_col: usize) -> Result<char, MoroError> {
    if *i >= chars.len() {
        return Err(MoroError::lex("unterminated string escape", Span::new(path, line, *col)));
    }
    let c = chars[*i];
    *i += 1; *col += 1;
    match c {
        'n' => Ok('\n'),
        't' => Ok('\t'),
        'r' => Ok('\r'),
        '\\' => Ok('\\'),
        '"' => Ok('"'),
        '{' => Ok('{'),
        '}' => Ok('}'),
        '0' => Ok('\0'),
        'u' => {
            if *i >= chars.len() || chars[*i] != '{' {
                return Err(MoroError::lex("expected '{' after \\u in string escape", Span::new(path, line, *col)));
            }
            *i += 1; *col += 1;
            let mut hex = String::new();
            while *i < chars.len() && chars[*i] != '}' {
                hex.push(chars[*i]);
                *i += 1; *col += 1;
            }
            if *i >= chars.len() {
                return Err(MoroError::lex("unterminated \\u{...} escape in string", Span::new(path, line, start_col)));
            }
            *i += 1; *col += 1;
            if hex.is_empty() || hex.len() > 6 {
                return Err(MoroError::lex(format!("invalid unicode escape '\\u{{{hex}}}'"), Span::new(path, line, *col)));
            }
            let cp = match u32::from_str_radix(&hex, 16) {
                Ok(v) => v,
                Err(_) => return Err(MoroError::lex(format!("invalid unicode escape '\\u{{{hex}}}'"), Span::new(path, line, *col))),
            };
            match char::from_u32(cp) {
                Some(ch) => Ok(ch),
                None => Err(MoroError::lex(format!("invalid unicode scalar '\\u{{{hex}}}'"), Span::new(path, line, *col))),
            }
        }
        _ => Err(MoroError::lex(format!("unknown escape \\{c}"), Span::new(path, line, *col))),
    }
}


pub fn lex(source: &str, path: &str) -> Result<Vec<Token>, MoroError> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut tokens = Vec::new();

    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            // leading-dot float literal, e.g. `.5`
            let start_col = col;
            let start = i;
            i += 1; col += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') { i += 1; col += 1; }
            let text: String = chars[start..i].iter().collect();
            let v: f64 = text.parse().unwrap_or(0.0);
            tokens.push(Token::new(TokenKind::Float(v), line, start_col));
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let comment_start_col = col;
            let comment_start_line = line;
            i += 2;
            col += 2;
            let mut closed = false;
            let mut depth = 1usize;
            while i < chars.len() {
                if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                    col += 2;
                } else if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                    col += 2;
                    if depth == 0 { closed = true; break; }
                } else if chars[i] == '\n' {
                    i += 1;
                    line += 1;
                    col = 1;
                } else {
                    i += 1;
                    col += 1;
                }
            }
            if !closed {
                return Err(MoroError::lex("unterminated block comment", Span::new(path, comment_start_line, comment_start_col)));
            }
            continue;
        }

        let start_col = col;
        let tok = match c {
            '(' => { i += 1; col += 1; TokenKind::LParen }
            ')' => { i += 1; col += 1; TokenKind::RParen }
            '{' => { i += 1; col += 1; TokenKind::LBrace }
            '}' => { i += 1; col += 1; TokenKind::RBrace }
            '[' => { i += 1; col += 1; TokenKind::LBracket }
            ']' => { i += 1; col += 1; TokenKind::RBracket }
            ',' => { i += 1; col += 1; TokenKind::Comma }
            ':' => { i += 1; col += 1; TokenKind::Colon }
            ';' => { i += 1; col += 1; TokenKind::Semicolon }
            '.' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '.' {
                    i += 1; col += 1;
                    if i < chars.len() && chars[i] == '=' { i += 1; col += 1; TokenKind::DotDotEq } else { TokenKind::DotDot }
                } else {
                    TokenKind::Dot
                }
            }
            '+' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' { i += 1; col += 1; TokenKind::PlusEq } else { TokenKind::Plus }
            }
            '*' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' { i += 1; col += 1; TokenKind::StarEq } else { TokenKind::Star }
            }
            '/' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' { i += 1; col += 1; TokenKind::SlashEq } else { TokenKind::Slash }
            }
            '%' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' { i += 1; col += 1; TokenKind::PercentEq } else { TokenKind::Percent }
            }
            '&' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '&' {
                    i += 1; col += 1;
                    TokenKind::AmpAmp
                } else {
                    return Err(MoroError::lex("unexpected character '&'; did you mean '&&'?", Span::new(path, line, start_col)));
                }
            }
            '|' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '|' {
                    i += 1; col += 1;
                    TokenKind::PipePipe
                } else {
                    return Err(MoroError::lex("unexpected character '|'; did you mean '||'?", Span::new(path, line, start_col)));
                }
            }
            '-' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '>' {
                    i += 1; col += 1;
                    TokenKind::Arrow
                } else if i < chars.len() && chars[i] == '=' {
                    i += 1; col += 1;
                    TokenKind::MinusEq
                } else {
                    TokenKind::Minus
                }
            }
            '=' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' {
                    i += 1; col += 1;
                    TokenKind::EqEq
                } else if i < chars.len() && chars[i] == '>' {
                    i += 1; col += 1;
                    TokenKind::FatArrow
                } else {
                    TokenKind::Eq
                }
            }
            '!' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' {
                    i += 1; col += 1;
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            '?' => {
                i += 1; col += 1;
                TokenKind::Question
            }
            '<' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' {
                    i += 1; col += 1;
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '=' {
                    i += 1; col += 1;
                    TokenKind::GtEq
                } else {
                    TokenKind::Gt
                }
            }
            '"' => {
                i += 1; col += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1; col += 1;
                        if i >= chars.len() {
                            return Err(MoroError::lex("unterminated string escape", Span::new(path, line, col)));
                        }
                        let esc = lex_escape(&chars, &mut i, &mut col, path, line, start_col)?;
                        s.push(esc);
                    } else {
                        if chars[i] == '\n' {
                            return Err(MoroError::lex("unterminated string literal", Span::new(path, line, start_col)));
                        }
                        s.push(chars[i]);
                        i += 1; col += 1;
                    }
                }
                if i >= chars.len() {
                    return Err(MoroError::lex("unterminated string literal", Span::new(path, line, start_col)));
                }
                i += 1; col += 1; // closing quote
                TokenKind::String(s)
            }
            c if c.is_ascii_digit() => {
                let start = i;
                if c == '0' && i + 1 < chars.len() && matches!(chars[i + 1], 'x' | 'X' | 'o' | 'O' | 'b' | 'B') {
                    let radix = match chars[i + 1].to_ascii_lowercase() { 'x' => 16, 'o' => 8, _ => 2 };
                    i += 2; col += 2;
                    let dstart = i;
                    while i < chars.len() && (chars[i].is_digit(radix) || chars[i] == '_') { i += 1; col += 1; }
                    let text: String = chars[start..i].iter().collect();
                    let digits: String = chars[dstart..i].iter().filter(|ch| **ch != '_').collect();
                    if digits.is_empty() {
                        return Err(MoroError::lex(format!("invalid integer literal: '{text}'"), Span::new(path, line, start_col)));
                    }
                    match i64::from_str_radix(&digits, radix) {
                        Ok(v) => TokenKind::Int(v),
                        Err(_) => return Err(MoroError::lex(format!("integer literal out of range: '{text}'"), Span::new(path, line, start_col))),
                    }
                } else {
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') { i += 1; col += 1; }
                    let mut is_float = false;
                    if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                        is_float = true;
                        i += 1; col += 1;
                        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') { i += 1; col += 1; }
                    }
                    if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                        let j = if i + 1 < chars.len() && (chars[i + 1] == '+' || chars[i + 1] == '-') { i + 2 } else { i + 1 };
                        if j < chars.len() && chars[j].is_ascii_digit() {
                            is_float = true;
                            while i < j { i += 1; col += 1; }
                            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') { i += 1; col += 1; }
                        }
                    }
                    let text: String = chars[start..i].iter().collect();
                    let clean = text.replace('_', "");
                    if is_float {
                        TokenKind::Float(clean.parse().unwrap_or(0.0))
                    } else {
                        match clean.parse::<i64>() { Ok(v) => TokenKind::Int(v), Err(_) => { if clean == "9223372036854775808" { TokenKind::Int(i64::MIN) } else { return Err(MoroError::lex(format!("integer literal out of range: '{text}'"), Span::new(path, line, start_col))) } } }
                    }
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut ident = String::new();
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    ident.push(chars[i]);
                    i += 1; col += 1;
                }
                if ident == "f" && i < chars.len() && chars[i] == '"' {
                    // interpolated string f"..."
                    i += 1; col += 1; // consume opening quote
                    let mut parts: Vec<InterpPart> = Vec::new();
                    let mut lit = String::new();
                    while i < chars.len() && chars[i] != '"' {
                        if chars[i] == '\\' {
                            i += 1; col += 1;
                            if i >= chars.len() { return Err(MoroError::lex("unterminated string escape", Span::new(path, line, col))); }
                            let esc = lex_escape(&chars, &mut i, &mut col, path, line, start_col)?;
                            lit.push(esc);
                        } else if chars[i] == '{' {
                            if i + 1 < chars.len() && chars[i + 1] == '{' {
                                lit.push('{'); i += 2; col += 2;
                            } else {
                                if !lit.is_empty() { parts.push(InterpPart::Lit(std::mem::take(&mut lit))); }
                                i += 1; col += 1; // consume '{'
                                let expr_start_line = line;
                                let expr_start_col = col;
                                let mut depth = 1usize;
                                let mut expr_src = String::new();
                                while i < chars.len() && depth > 0 {
                                    let ch = chars[i];
                                    if ch == '"' {
                                        // consume string literal inside expr
                                        expr_src.push(ch); i += 1; col += 1;
                                        while i < chars.len() && chars[i] != '"' {
                                            if chars[i] == '\\' { expr_src.push(chars[i]); i += 1; col += 1; if i < chars.len() { expr_src.push(chars[i]); i += 1; col += 1; } }
                                            else { if chars[i] == '\n' { line += 1; col = 1; } else { col += 1; } expr_src.push(chars[i]); i += 1; }
                                        }
                                        if i < chars.len() { expr_src.push('"'); i += 1; col += 1; }
                                    } else if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                                        while i < chars.len() && chars[i] != '\n' { expr_src.push(chars[i]); i += 1; col += 1; }
                                    } else if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                                        expr_src.push(chars[i]); expr_src.push(chars[i + 1]); i += 2; col += 2;
                                        while i < chars.len() {
                                            if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                                                expr_src.push(chars[i]); expr_src.push(chars[i + 1]); i += 2; col += 2; break;
                                            }
                                            if chars[i] == '\n' { line += 1; col = 1; } else { col += 1; }
                                            expr_src.push(chars[i]); i += 1;
                                        }
                                    } else if ch == '{' { depth += 1; expr_src.push(ch); i += 1; col += 1; }
                                    else if ch == '}' { depth -= 1; if depth == 0 { i += 1; col += 1; } else { expr_src.push(ch); i += 1; col += 1; } }
                                    else if ch == '\n' { expr_src.push(ch); i += 1; line += 1; col = 1; }
                                    else { expr_src.push(ch); i += 1; col += 1; }
                                }
                                if depth != 0 { return Err(MoroError::lex("unterminated interpolation '{'", Span::new(path, expr_start_line, expr_start_col))); }
                                // lex inner expr tokens and adjust spans
                                let mut inner_tokens = lex(&expr_src, path)?;
                                inner_tokens.retain(|t| !matches!(t.kind, TokenKind::Eof));
                                for t in &mut inner_tokens {
                                    if t.line == 1 { t.col = t.col + expr_start_col - 1; }
                                    t.line = t.line + expr_start_line - 1;
                                }
                                parts.push(InterpPart::Expr(inner_tokens));
                            }
                        } else if chars[i] == '}' {
                            if i + 1 < chars.len() && chars[i + 1] == '}' {
                                lit.push('}'); i += 2; col += 2;
                            } else {
                                return Err(MoroError::lex("unmatched '}' in f-string; use '}}' to escape", Span::new(path, line, col)));
                            }
                        } else {
                            if chars[i] == '\n' { return Err(MoroError::lex("unterminated f-string literal", Span::new(path, line, start_col))); }
                            lit.push(chars[i]); i += 1; col += 1;
                        }
                    }
                    if i >= chars.len() { return Err(MoroError::lex("unterminated f-string literal", Span::new(path, line, start_col))); }
                    i += 1; col += 1; // closing quote
                    if !lit.is_empty() { parts.push(InterpPart::Lit(lit)); }
                    let has_expr = parts.iter().any(|p| matches!(p, InterpPart::Expr(_)));
                    if !has_expr {
                        let s = parts.into_iter().map(|p| match p { InterpPart::Lit(s) => s, _ => String::new() }).collect::<String>();
                        TokenKind::String(s)
                    } else {
                        TokenKind::InterpolatedString(parts)
                    }
                } else {
                    match ident.as_str() {
                        "fn" => TokenKind::Fn,
                        "let" => TokenKind::Let,
                        "mut" => TokenKind::Mut,
                        "if" => TokenKind::If,
                        "else" => TokenKind::Else,
                        "while" => TokenKind::While,
                        "loop" => TokenKind::Loop,
                        "for" => TokenKind::For,
                        "in" => TokenKind::In,
                        "return" => TokenKind::Return,
                        "break" => TokenKind::Break,
                        "continue" => TokenKind::Continue,
                        "struct" => TokenKind::Struct,
                        "enum" => TokenKind::Enum,
                        "match" => TokenKind::Match,
                        "true" => TokenKind::Bool(true),
                        "false" => TokenKind::Bool(false),
                        "import" => TokenKind::Import,
                        "as" => TokenKind::As,
                        "pub" => TokenKind::Pub,
                        "class" => TokenKind::Class,
                        "impl" => TokenKind::Impl,
                        "trait" => TokenKind::Trait,
                        "self" => TokenKind::SelfKw,
                        _ => TokenKind::Ident(ident),
                    }
                }
            }
            _ => return Err(MoroError::lex(format!("unexpected character '{}'", c), Span::new(path, line, col))),
        };
        tokens.push(Token::new(tok, line, start_col));
    }
    tokens.push(Token::new(TokenKind::Eof, line, col));
    Ok(tokens)
}
