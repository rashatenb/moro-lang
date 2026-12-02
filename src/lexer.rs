use crate::error::{MoroError, Span};
use crate::token::{Token, TokenKind};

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
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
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
            '.' => { i += 1; col += 1; TokenKind::Dot }
            '+' => { i += 1; col += 1; TokenKind::Plus }
            '*' => { i += 1; col += 1; TokenKind::Star }
            '/' => { i += 1; col += 1; TokenKind::Slash }
            '-' => {
                i += 1; col += 1;
                if i < chars.len() && chars[i] == '>' {
                    i += 1; col += 1;
                    TokenKind::Arrow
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
                        let esc = match chars[i] {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            '\\' => '\\',
                            '"' => '"',
                            _ => return Err(MoroError::lex(format!("unknown escape \\{}", chars[i]), Span::new(path, line, col))),
                        };
                        s.push(esc);
                        i += 1; col += 1;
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
                let mut n: i64 = 0;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    n = n.saturating_mul(10).saturating_add((chars[i] as i64) - ('0' as i64));
                    i += 1; col += 1;
                }
                TokenKind::Int(n)
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut ident = String::new();
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    ident.push(chars[i]);
                    i += 1; col += 1;
                }
                match ident.as_str() {
                    "fn" => TokenKind::Fn,
                    "let" => TokenKind::Let,
                    "mut" => TokenKind::Mut,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "while" => TokenKind::While,
                    "return" => TokenKind::Return,
                    "break" => TokenKind::Break,
                    "continue" => TokenKind::Continue,
                    "struct" => TokenKind::Struct,
                    "match" => TokenKind::Match,
                    "true" => TokenKind::Bool(true),
                    "false" => TokenKind::Bool(false),
                    "import" => TokenKind::Import,
                    "as" => TokenKind::As,
                    "pub" => TokenKind::Pub,
                    "class" => TokenKind::Class,
                    "impl" => TokenKind::Impl,
                    "self" => TokenKind::SelfKw,
                    _ => TokenKind::Ident(ident),
                }
            }
            _ => return Err(MoroError::lex(format!("unexpected character '{}'", c), Span::new(path, line, col))),
        };
        tokens.push(Token::new(tok, line, start_col));
    }
    tokens.push(Token::new(TokenKind::Eof, line, col));
    Ok(tokens)
}
