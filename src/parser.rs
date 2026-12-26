use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::error::{MoroError, Span};
use crate::token::{Token, TokenKind};

pub fn parse(tokens: &[Token], path: &str) -> Result<Program, MoroError> {
    let mut p = Parser { tokens, pos: 0, path: path.to_string() };
    p.parse_program()
}

/// Canonical Moro-syntax spelling of a type, used as the string form of a
/// trait impl type argument (e.g. `i64`, `Option[i64]`, `Result[i64,string]`).
fn canonical_type_name(t: &TypeName) -> String {
    match t {
        TypeName::I32 => "i32".to_string(),
        TypeName::I64 => "i64".to_string(),
        TypeName::F64 => "f64".to_string(),
        TypeName::Bool => "bool".to_string(),
        TypeName::String => "string".to_string(),
        TypeName::Unit => "()".to_string(),
        TypeName::SelfType => "Self".to_string(),
        TypeName::Array(x) => format!("[{}]", canonical_type_name(x)),
        TypeName::Option(x) => format!("Option[{}]", canonical_type_name(x)),
        TypeName::Result(x, y) => format!("Result[{},{}]", canonical_type_name(x), canonical_type_name(y)),
        TypeName::Map(x, y) => format!("Map[{},{}]", canonical_type_name(x), canonical_type_name(y)),
        TypeName::Fn(ts, r) => format!("fn({})->{}", ts.iter().map(canonical_type_name).collect::<Vec<_>>().join(","), canonical_type_name(r)),
        TypeName::Named(n, a) if a.is_empty() => n.clone(),
        TypeName::Named(n, a) => format!("{}[{}]", n, a.iter().map(canonical_type_name).collect::<Vec<_>>().join(",")),
        TypeName::Qualified { module, name, args } if args.is_empty() => format!("{}.{}", module, name),
        TypeName::Qualified { module, name, args } => format!("{}.{}[{}]", module, name, args.iter().map(canonical_type_name).collect::<Vec<_>>().join(",")),
    }
}

/// Normalized signature for override comparison: self types (the derived
/// name, any ancestor name, `Self`, or `SelfType`) all collapse.
fn override_sig_key(f: &Function, self_names: &HashSet<String>) -> (Vec<(bool, TypeName)>, TypeName, Vec<String>) {
    fn norm(t: &TypeName, self_names: &HashSet<String>) -> TypeName {
        match t {
            TypeName::Named(n, a) if a.is_empty() && self_names.contains(n) => TypeName::SelfType,
            TypeName::Named(n, a) => TypeName::Named(n.clone(), a.iter().map(|x| norm(x, self_names)).collect()),
            TypeName::Array(x) => TypeName::Array(Box::new(norm(x, self_names))),
            TypeName::Option(x) => TypeName::Option(Box::new(norm(x, self_names))),
            TypeName::Result(x, y) => TypeName::Result(Box::new(norm(x, self_names)), Box::new(norm(y, self_names))),
            TypeName::Map(x, y) => TypeName::Map(Box::new(norm(x, self_names)), Box::new(norm(y, self_names))),
            TypeName::Fn(ts, r) => TypeName::Fn(ts.iter().map(|x| norm(x, self_names)).collect(), Box::new(norm(r, self_names))),
            TypeName::Qualified { module, name, args } => TypeName::Qualified { module: module.clone(), name: name.clone(), args: args.iter().map(|x| norm(x, self_names)).collect() },
            other => other.clone(),
        }
    }
    let params = f.params.iter().map(|p| {
        let ty = if p.name == "self" { TypeName::SelfType } else { norm(&p.ty, self_names) };
        (p.mutable, ty)
    }).collect::<Vec<_>>();
    let ret = f.return_type.as_ref().map(|t| norm(t, self_names)).unwrap_or(TypeName::Unit);
    (params, ret, f.type_params.clone())
}

struct ExpandCtx<'a> {
    structs: &'a [StructDef],
    name_to_idx: &'a HashMap<String, usize>,
    enum_names: &'a [String],
    path: &'a str,
    expand_fields: bool,
}

fn expand_one(
    idx: usize,
    ctx: &ExpandCtx,
    memo: &mut HashMap<String, (Vec<FieldDef>, Vec<Function>)>,
    visiting: &mut Vec<String>,
) -> Result<(Vec<FieldDef>, Vec<Function>), MoroError> {
    let structs = ctx.structs;
    let name_to_idx = ctx.name_to_idx;
    let path = ctx.path;
    let s = &structs[idx];
    let name = s.name.clone();
    if let Some(v) = memo.get(&name) { return Ok(v.clone()); }
    if visiting.contains(&name) {
        return Err(MoroError::type_err(format!("cyclic base chain at '{}'", name), Some(Span::new(path, s.line, s.col))));
    }
    // all ancestor names (for self-type normalization in override checks)
    let mut self_names: HashSet<String> = HashSet::new();
    self_names.insert(name.clone());
    let mut stack: Vec<String> = s.bases.clone();
    while let Some(bn) = stack.pop() {
        if self_names.insert(bn.clone())
            && let Some(&bi) = name_to_idx.get(&bn) {
            stack.extend(structs[bi].bases.iter().cloned());
        }
    }
    visiting.push(name.clone());
    let span = Span::new(path, s.line, s.col);
    let mut fields: Vec<FieldDef> = Vec::new();
    let mut methods: Vec<Function> = Vec::new();
    let mut ambiguous: Vec<String> = Vec::new();
    for bname in &s.bases.clone() {
        let Some(&bidx) = name_to_idx.get(bname) else {
            if ctx.enum_names.iter().any(|e| e == bname) {
                return Err(MoroError::type_err(format!("base '{}' of '{}' is not a struct or class", bname, name), Some(span)));
            }
            return Err(MoroError::type_err(format!("unknown base type '{}' for '{}'", bname, name), Some(span)));
        };
        if structs[bidx].type_params != s.type_params {
            return Err(MoroError::type_err(format!("base '{}' of '{}' must have the same type parameters as '{}'", bname, name, name), Some(span)));
        }
        let (bfields, bmethods) = expand_one(bidx, ctx, memo, visiting)?;
        if ctx.expand_fields {
            for bf in bfields {
                if fields.iter().any(|x| x.name == bf.name) {
                    return Err(MoroError::type_err(format!("field '{}' of '{}' is inherited from two bases", bf.name, name), Some(span)));
                }
                fields.push(bf);
            }
        }
        for mut bm in bmethods {
            for p in bm.params.iter_mut() {
                if p.name == "self" { p.ty = TypeName::Named(name.clone(), Vec::new()); }
            }
            if methods.iter().any(|x| x.name == bm.name) {
                if !ambiguous.contains(&bm.name) { ambiguous.push(bm.name.clone()); }
            } else {
                methods.push(bm);
            }
        }
    }
    if ctx.expand_fields {
        for f in &s.fields {
            if fields.iter().any(|x| x.name == f.name) {
                return Err(MoroError::type_err(format!("duplicate field '{}' in struct '{}' (already inherited)", f.name, name), Some(span)));
            }
            fields.push(f.clone());
        }
    } else {
        fields = s.fields.clone();
    }
    for m in &s.methods {
        if let Some(pos) = methods.iter().position(|x| x.name == m.name) {
            if override_sig_key(&methods[pos], &self_names) != override_sig_key(m, &self_names) {
                return Err(MoroError::type_err(format!("method '{}' in '{}' has incompatible signature with inherited method", m.name, name), Some(Span::new(path, m.line, m.col))));
            }
            methods[pos] = m.clone();
            ambiguous.retain(|x| x != &m.name);
        } else {
            methods.push(m.clone());
        }
    }
    if let Some(bad) = ambiguous.first() {
        return Err(MoroError::type_err(format!("method '{}' in '{}' is inherited from multiple bases", bad, name), Some(span)));
    }
    visiting.pop();
    let out = (fields, methods);
    memo.insert(name, out.clone());
    Ok(out)
}

/// Flatten struct/class bases in place: derived fields = base fields (in
/// listed order, recursively) followed by own fields; derived methods =
/// inherited copies (self retargeted to the derived type) with own methods
/// overriding/appending. With `expand_fields == false` only methods are
/// recomputed (fields of the skeleton are already flattened).
pub fn expand_struct_bases(structs: &mut [StructDef], enum_names: &[String], path: &str, expand_fields: bool) -> Result<(), MoroError> {
    if structs.iter().all(|s| s.bases.is_empty()) { return Ok(()); }
    let mut name_to_idx: HashMap<String, usize> = HashMap::new();
    for (i, s) in structs.iter().enumerate() { name_to_idx.entry(s.name.clone()).or_insert(i); }
    let mut memo: HashMap<String, (Vec<FieldDef>, Vec<Function>)> = HashMap::new();
    for idx in 0..structs.len() {
        let ctx = ExpandCtx { structs, name_to_idx: &name_to_idx, enum_names, path, expand_fields };
        let (fields, methods) = expand_one(idx, &ctx, &mut memo, &mut Vec::new())?;
        if expand_fields { structs[idx].fields = fields; }
        structs[idx].methods = methods;
    }
    Ok(())
}

pub fn parse_expr_from_tokens(tokens: &[Token], path: &str) -> Result<Expr, MoroError> {
    if tokens.is_empty() {
        return Err(MoroError::parse("empty interpolation expression", Span::new(path, 1, 1)));
    }
    let mut toks = tokens.to_vec();
    let last = toks.last().cloned().unwrap();
    toks.push(Token { kind: TokenKind::Eof, line: last.line, col: last.col + 1 });
    let mut p = Parser { tokens: &toks, pos: 0, path: path.to_string() };
    let expr = p.parse_expr()?;
    if !matches!(p.peek().kind, TokenKind::Eof) {
        return Err(MoroError::parse("unexpected tokens after interpolation expression", p.span()));
    }
    Ok(expr)
}

/// A scanned source file: a Program skeleton whose function/method bodies are
/// empty, plus the raw token chunk of every body (parallel arrays).
pub struct StreamedFile {
    pub skeleton: Program,
    pub fn_chunks: Vec<Vec<Token>>,
    pub struct_method_chunks: Vec<Vec<Vec<Token>>>,
    pub impl_method_chunks: Vec<Vec<Vec<Token>>>,
}

fn with_eof(mut toks: Vec<Token>) -> Vec<Token> {
    let (line, col) = toks.last().map(|t| (t.line, t.col + 1)).unwrap_or((1, 1));
    toks.push(Token { kind: TokenKind::Eof, line, col });
    toks
}

fn matching_brace(tokens: &[Token], lb_pos: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = lb_pos;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth -= 1;
                if depth == 0 { return Some(i); }
            }
            TokenKind::Eof => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn first_brace(tokens: &[Token], from: usize) -> Option<usize> {
    (from..tokens.len()).find(|&i| matches!(tokens[i].kind, TokenKind::LBrace))
}

/// Scan tokens at the top level without building function bodies: returns a
/// skeleton Program (signatures only, empty bodies) plus per-function token
/// chunks that can be parsed one at a time via `parse_fn_chunk`.
pub fn scan_stream(tokens: &[Token], path: &str) -> Result<StreamedFile, MoroError> {
    let err_span = tokens.last().map(|t| Span::new(path, t.line, t.col)).unwrap_or_else(|| Span::new(path, 1, 1));
    let mut skeleton_toks: Vec<Token> = Vec::new();
    let mut fn_chunks: Vec<Vec<Token>> = Vec::new();
    let mut struct_method_chunks: Vec<Vec<Vec<Token>>> = Vec::new();
    let mut impl_method_chunks: Vec<Vec<Vec<Token>>> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() && !matches!(tokens[i].kind, TokenKind::Eof) {
        let start = i;
        if matches!(tokens[i].kind, TokenKind::Pub) { i += 1; }
        match tokens.get(i).map(|t| &t.kind) {
            Some(TokenKind::Import) => {
                let mut j = i;
                while j < tokens.len() && !matches!(tokens[j].kind, TokenKind::Semicolon | TokenKind::Eof) { j += 1; }
                if j < tokens.len() && matches!(tokens[j].kind, TokenKind::Semicolon) { j += 1; }
                skeleton_toks.extend_from_slice(&tokens[start..j]);
                i = j;
            }
            Some(TokenKind::Fn) => {
                let lb = first_brace(tokens, i).ok_or_else(|| MoroError::parse("expected '{' for function body", err_span.clone()))?;
                let rb = matching_brace(tokens, lb).ok_or_else(|| MoroError::parse("unbalanced braces: missing closing '}'", err_span.clone()))?;
                fn_chunks.push(tokens[start..=rb].to_vec());
                skeleton_toks.extend_from_slice(&tokens[start..lb]);
                skeleton_toks.push(tokens[lb].clone());
                skeleton_toks.push(Token { kind: TokenKind::RBrace, line: tokens[rb].line, col: tokens[rb].col });
                i = rb + 1;
            }
            Some(TokenKind::Enum) | Some(TokenKind::Trait) => {
                let lb = first_brace(tokens, i).ok_or_else(|| MoroError::parse("expected '{'", err_span.clone()))?;
                let rb = matching_brace(tokens, lb).ok_or_else(|| MoroError::parse("unbalanced braces: missing closing '}'", err_span.clone()))?;
                skeleton_toks.extend_from_slice(&tokens[start..=rb]);
                i = rb + 1;
            }
            Some(TokenKind::Struct) | Some(TokenKind::Class) | Some(TokenKind::Impl) => {
                let is_impl = matches!(tokens[i].kind, TokenKind::Impl);
                let lb = first_brace(tokens, i).ok_or_else(|| MoroError::parse("expected '{'", err_span.clone()))?;
                let rb = matching_brace(tokens, lb).ok_or_else(|| MoroError::parse("unbalanced braces: missing closing '}'", err_span.clone()))?;
                let mut chunks: Vec<Vec<Token>> = Vec::new();
                let mut pos = start;
                let mut j = lb + 1;
                while j < rb {
                    let is_pub_fn = matches!(tokens[j].kind, TokenKind::Pub) && matches!(tokens.get(j + 1).map(|t| &t.kind), Some(TokenKind::Fn));
                    let is_fn = matches!(tokens[j].kind, TokenKind::Fn);
                    if is_pub_fn || is_fn {
                        let fn_pos = if is_pub_fn { j + 1 } else { j };
                        let mstart = j;
                        if let Some(mlb) = first_brace(tokens, fn_pos)
                            && mlb < rb
                            && let Some(mrb) = matching_brace(tokens, mlb)
                            && mrb < rb
                        {
                            chunks.push(tokens[mstart..=mrb].to_vec());
                            skeleton_toks.extend_from_slice(&tokens[pos..mlb]);
                            skeleton_toks.push(tokens[mlb].clone());
                            skeleton_toks.push(Token { kind: TokenKind::RBrace, line: tokens[mrb].line, col: tokens[mrb].col });
                            pos = mrb + 1;
                            j = mrb + 1;
                            continue;
                        }
                        break;
                    }
                    j += 1;
                }
                skeleton_toks.extend_from_slice(&tokens[pos..=rb]);
                if is_impl { impl_method_chunks.push(chunks); } else { struct_method_chunks.push(chunks); }
                i = rb + 1;
            }
            _ => {
                // Unknown top-level token: copy it into the skeleton and let
                // the regular parser produce its usual error.
                skeleton_toks.push(tokens[i].clone());
                i += 1;
            }
        }
    }
    let skeleton_toks = with_eof(skeleton_toks);
    let skeleton = parse(&skeleton_toks, path)?;
    Ok(StreamedFile { skeleton, fn_chunks, struct_method_chunks, impl_method_chunks })
}

/// Parse one captured function/method chunk (with optional leading `pub`).
pub fn parse_fn_chunk(toks: &[Token], path: &str, allow_self: bool, self_type: Option<&str>) -> Result<Function, MoroError> {
    let toks = with_eof(toks.to_vec());
    let mut p = Parser { tokens: &toks, pos: 0, path: path.to_string() };
    let is_pub = if matches!(p.peek().kind, TokenKind::Pub) { p.bump(); true } else { false };
    p.parse_function(is_pub, allow_self, self_type)
}

/// Implicit tail return: in a function/lambda with a declared non-Unit return
/// type, a trailing expression statement (or a trailing statement-match whose
/// arm bodies yield values) counts as the implicit return value. Desugared
/// to an explicit `return` so all backends and the checker agree.
fn desugar_tail_return(stmts: &mut [Stmt], ret: &Option<TypeName>) {
    let Some(rt) = ret else { return };
    if matches!(rt, TypeName::Unit) { return; }
    // If an earlier top-level statement already returns unconditionally, the
    // trailing expression is unreachable — leave it as a plain statement
    // instead of turning it into a (wrongly typed) return.
    let n = stmts.len();
    if n > 1 && stmts[..n - 1].iter().any(|s| matches!(s, Stmt::Return { .. })) { return; }
    let Some(last) = stmts.last_mut() else { return };
    let placeholder = Stmt::Break { line: 0, col: 0 };
    let (value, line, col) = match std::mem::replace(last, placeholder) {
        Stmt::Expr(e) => { let (l, c) = e.line_col(); (Some(e), l, c) }
        Stmt::Match { expr, arms, line, col } => {
            let arms = arms.into_iter().map(|a| {
                let mut block = a.body;
                // An arm ending in `return X;` yields X as the match value
                // (the enclosing desugared return then exits with it).
                if let Some(Stmt::Return { value: Some(e), .. }) = block.stmts.last_mut() {
                    // placeholder swap via take of value expr
                    let taken = std::mem::replace(e, Expr::Int(0, 0, 0));
                    *block.stmts.last_mut().unwrap() = Stmt::Expr(taken);
                }
                MatchExprArm {
                    pattern: a.pattern,
                    guard: a.guard,
                    body: Expr::Block { block, line: a.line, col: a.col },
                    line: a.line,
                    col: a.col,
                }
            }).collect();
            (Some(Expr::Match { expr: Box::new(expr), arms, line, col }), line, col)
        }
        other => { *last = other; return; }
    };
    *last = Stmt::Return { value, line, col };
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    path: String,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }
    fn at(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }
    fn at_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }
    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if !self.at_eof() { self.pos += 1; }
        t
    }
    fn span(&self) -> Span {
        let t = self.peek();
        Span::new(&self.path, t.line, t.col)
    }
    fn expect(&mut self, kind: &TokenKind, msg: &str) -> Result<Token, MoroError> {
        if self.at(kind) { Ok(self.bump()) } else {
            Err(MoroError::parse(format!("{}, got {}", msg, self.peek().kind.describe()), self.span()))
        }
    }
    fn expect_ident(&mut self, msg: &str) -> Result<(String, usize, usize), MoroError> {
        let t = self.bump();
        match t.kind {
            TokenKind::Ident(s) => Ok((s, t.line, t.col)),
            other => Err(MoroError::parse(format!("{}, got {}", msg, other.describe()), Span::new(&self.path, t.line, t.col))),
        }
    }

    fn looks_like_struct_lit(&self, type_name: &str) -> bool {
        if !self.at(&TokenKind::LBrace) { return false; }
        let next = self.pos + 1;
        if next >= self.tokens.len() { return false; }
        match &self.tokens[next].kind {
            TokenKind::RBrace => true,
            TokenKind::Ident(_) => {
                if next + 1 >= self.tokens.len() { return false; }
                match &self.tokens[next + 1].kind {
                    // `Ident :: Variant` is an enum pattern, not a struct field
                    TokenKind::Colon => !(next + 2 < self.tokens.len() && matches!(self.tokens[next + 2].kind, TokenKind::Colon)),
                    // shorthand init `Point { x, y }`: only for PascalCase type names,
                    // so block statements like `if cond { x }` are not misread
                    TokenKind::Comma | TokenKind::RBrace => type_name.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn parse_decl_type_params(&mut self) -> Result<Vec<String>, MoroError> {
        if !self.at(&TokenKind::Lt) { return Ok(Vec::new()); }
        self.bump();
        let mut params = Vec::new();
        loop {
            let (n, _, _) = self.expect_ident("expected type parameter name")?;
            params.push(n);
            if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
        }
        self.expect(&TokenKind::Gt, "expected '>' after type parameters")?;
        Ok(params)
    }

    fn parse_program(&mut self) -> Result<Program, MoroError> {
        let mut imports = Vec::new();
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut impls = Vec::new();
        let mut traits = Vec::new();
        let mut functions = Vec::new();
        while !self.at_eof() {
            let is_pub = if self.at(&TokenKind::Pub) { self.bump(); true } else { false };
            if self.at(&TokenKind::Import) {
                if is_pub { return Err(MoroError::parse("import cannot be pub", self.span())); }
                imports.push(self.parse_import()?);
            } else if self.at(&TokenKind::Enum) {
                enums.push(self.parse_enum_decl(is_pub)?);
            } else if self.at(&TokenKind::Struct) {
                structs.push(self.parse_struct_or_class(is_pub, false)?);
            } else if self.at(&TokenKind::Class) {
                structs.push(self.parse_struct_or_class(is_pub, true)?);
            } else if self.at(&TokenKind::Impl) {
                if is_pub { return Err(MoroError::parse("impl cannot be pub", self.span())); }
                impls.push(self.parse_impl()?);
            } else if self.at(&TokenKind::Trait) {
                traits.push(self.parse_trait(is_pub)?);
            } else if self.at(&TokenKind::Fn) {
                functions.push(self.parse_function(is_pub, false, None)?);
            } else {
                return Err(MoroError::parse(
                    format!("expected import/struct/class/impl/trait/enum/fn, got {}", self.peek().kind.describe()),
                    self.span(),
                ));
            }
        }
        let enum_names: Vec<String> = enums.iter().map(|e| e.name.clone()).collect();
        let path = self.path.clone();
        expand_struct_bases(&mut structs, &enum_names, &path, true)?;
        Ok(Program { imports, structs, enums, impls, traits, functions })
    }

    fn parse_import(&mut self) -> Result<ImportDecl, MoroError> {
        let t = self.expect(&TokenKind::Import, "expected 'import'")?;
        let path_tok = self.bump();
        let path = match path_tok.kind {
            TokenKind::String(s) => s,
            other => return Err(MoroError::parse(format!("expected import path string, got {}", other.describe()), Span::new(&self.path, path_tok.line, path_tok.col))),
        };
        let alias = if self.at(&TokenKind::As) {
            self.bump();
            let (name, _, _) = self.expect_ident("expected import alias")?;
            Some(name)
        } else { None };
        self.expect(&TokenKind::Semicolon, "expected ';' after import")?;
        Ok(ImportDecl { path, alias, line: t.line, col: t.col })
    }

    fn parse_struct_or_class(&mut self, is_pub: bool, is_class: bool) -> Result<StructDef, MoroError> {
        let st = if is_class {
            self.expect(&TokenKind::Class, "expected 'class'")?
        } else {
            self.expect(&TokenKind::Struct, "expected 'struct'")?
        };
        let (name, _, _) = self.expect_ident("expected type name")?;
        let type_params = self.parse_decl_type_params()?;
        let mut bases = Vec::new();
        if self.at(&TokenKind::LParen) {
            self.bump();
            if !self.at(&TokenKind::RParen) {
                loop {
                    let (b, _, _) = self.expect_ident("expected base type name")?;
                    bases.push(b);
                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                }
            }
            self.expect(&TokenKind::RParen, "expected ')' after base types")?;
        }
        self.expect(&TokenKind::LBrace, "expected '{' after type name")?;
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            let method_pub = if self.at(&TokenKind::Pub) { self.bump(); true } else { false };
            if self.at(&TokenKind::Fn) {
                methods.push(self.parse_function(method_pub, true, Some(&name))?);
            } else {
                if method_pub { return Err(MoroError::parse("field cannot be pub", self.span())); }
                let (fname, _, _) = self.expect_ident("expected field name")?;
                self.expect(&TokenKind::Colon, "expected ':' after field name")?;
                let ty = self.parse_type()?;
                fields.push(FieldDef { name: fname, ty });
                if self.at(&TokenKind::Comma) || self.at(&TokenKind::Semicolon) { self.bump(); }
            }
        }
        self.expect(&TokenKind::RBrace, "expected '}' after type body")?;
        Ok(StructDef { is_pub, is_class, name, bases, type_params, fields, methods, line: st.line, col: st.col })
    }

    fn parse_enum_decl(&mut self, is_pub: bool) -> Result<EnumDef, MoroError> {
        let t = self.expect(&TokenKind::Enum, "expected 'enum'")?;
        let (name, _, _) = self.expect_ident("expected enum name")?;
        let type_params = self.parse_decl_type_params()?;
        self.expect(&TokenKind::LBrace, "expected '{' after enum name")?;
        let mut variants = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            if self.at(&TokenKind::Pub) {
                return Err(MoroError::parse("variant cannot be pub", self.span()));
            }
            let (vname, _, _) = self.expect_ident("expected variant name")?;
            let mut fields = Vec::new();
            if self.at(&TokenKind::LParen) {
                self.bump();
                if !self.at(&TokenKind::RParen) {
                    loop {
                        if self.at(&TokenKind::RParen) { break; }
                        fields.push(self.parse_type()?);
                        if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                    }
                }
                self.expect(&TokenKind::RParen, "expected ')' after variant fields")?;
            }
            variants.push(EnumVariant { name: vname, fields });
            if self.at(&TokenKind::Comma) || self.at(&TokenKind::Semicolon) { self.bump(); }
        }
        self.expect(&TokenKind::RBrace, "expected '}' after enum body")?;
        Ok(EnumDef { is_pub, name, type_params, variants, line: t.line, col: t.col })
    }

    fn parse_impl(&mut self) -> Result<ImplDef, MoroError> {
        let t = self.expect(&TokenKind::Impl, "expected 'impl'")?;
        let (first, _, _) = self.expect_ident("expected impl trait or type name")?;
        // `<...>` holds full types: parameter names for a plain impl
        // (`impl Box<T>`) or concrete type arguments for a trait impl
        // (`impl Box<Option[i64]> for Sq`).
        let (type_params, trait_args): (Vec<String>, Vec<TypeName>) = if self.at(&TokenKind::Lt) {
            self.bump();
            let mut params = Vec::new();
            let mut args = Vec::new();
            loop {
                let ty = self.parse_type()?;
                params.push(canonical_type_name(&ty));
                args.push(ty);
                if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
            }
            self.expect(&TokenKind::Gt, "expected '>' after type parameters")?;
            (params, args)
        } else { (Vec::new(), Vec::new()) };
        let (trait_name, name) = if self.at(&TokenKind::For) {
            self.bump();
            let (ty, _, _) = self.expect_ident("expected type name after 'for'")?;
            (Some(first), ty)
        } else {
            (None, first)
        };
        self.expect(&TokenKind::LBrace, "expected '{' after impl name")?;
        let mut methods = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            let is_pub = if self.at(&TokenKind::Pub) { self.bump(); true } else { false };
            if self.at(&TokenKind::Fn) {
                methods.push(self.parse_function(is_pub, true, Some(&name))?);
            } else {
                return Err(MoroError::parse("impl block only supports methods", self.span()));
            }
        }
        self.expect(&TokenKind::RBrace, "expected '}' after impl body")?;
        Ok(ImplDef { name, trait_name, type_params, trait_args, methods, line: t.line, col: t.col })
    }

    fn parse_trait(&mut self, is_pub: bool) -> Result<TraitDef, MoroError> {
        let t = self.expect(&TokenKind::Trait, "expected 'trait'")?;
        let (name, _, _) = self.expect_ident("expected trait name")?;
        let type_params = self.parse_decl_type_params()?;
        self.expect(&TokenKind::LBrace, "expected '{' after trait name")?;
        let mut methods = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            if self.at(&TokenKind::Pub) {
                return Err(MoroError::parse("trait methods cannot be pub (visibility is set by the impl)", self.span()));
            }
            methods.push(self.parse_trait_method()?);
        }
        self.expect(&TokenKind::RBrace, "expected '}' after trait body")?;
        Ok(TraitDef { is_pub, name, type_params, methods, line: t.line, col: t.col })
    }

    fn parse_trait_method(&mut self) -> Result<Function, MoroError> {
        let fn_tok = self.expect(&TokenKind::Fn, "expected 'fn' in trait")?;
        let (name, _, _) = self.expect_ident("expected method name")?;
        let type_params = self.parse_decl_type_params()?;
        self.expect(&TokenKind::LParen, "expected '('")?;
        let mut params = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                params.push(self.parse_param(true, Some("Self"))?);
                if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
            }
        }
        self.expect(&TokenKind::RParen, "expected ')'")?;
        let return_type = if self.at(&TokenKind::Arrow) {
            self.bump();
            Some(self.parse_type()?)
        } else { None };
        self.expect(&TokenKind::Semicolon, "expected ';' after trait method signature (trait methods have no bodies)")?;
        Ok(Function { is_pub: false, name, type_params, params, return_type, body: Block { stmts: Vec::new() }, line: fn_tok.line, col: fn_tok.col })
    }

    fn parse_function(&mut self, is_pub: bool, allow_self: bool, self_type: Option<&str>) -> Result<Function, MoroError> {
        let fn_tok = self.expect(&TokenKind::Fn, "expected 'fn'")?;
        let (name, _, _) = self.expect_ident("expected function name")?;
        let type_params = self.parse_decl_type_params()?;
        self.expect(&TokenKind::LParen, "expected '('")?;
        let mut params = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                params.push(self.parse_param(allow_self, self_type)?);
                if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
            }
        }
        self.expect(&TokenKind::RParen, "expected ')'")?;
        let return_type = if self.at(&TokenKind::Arrow) {
            self.bump();
            Some(self.parse_type()?)
        } else { None };
        let mut body = self.parse_block()?;
        desugar_tail_return(&mut body.stmts, &return_type);
        Ok(Function { is_pub, name, type_params, params, return_type, body, line: fn_tok.line, col: fn_tok.col })
    }

    fn parse_param(&mut self, allow_self: bool, self_type: Option<&str>) -> Result<Param, MoroError> {
        let mutable = if self.at(&TokenKind::Mut) { self.bump(); true } else { false };
        if self.at(&TokenKind::SelfKw) {
            let t = self.bump();
            if !allow_self {
                return Err(MoroError::parse("self is only allowed in methods", Span::new(&self.path, t.line, t.col)));
            }
            let ty = TypeName::Named(self_type.unwrap_or("Self").to_string(), Vec::new());
            return Ok(Param { mutable, name: "self".to_string(), ty });
        }
        let (pname, line, col) = self.expect_ident("expected parameter name")?;
        if pname == "self" && !allow_self {
            return Err(MoroError::parse("self is only allowed in methods", Span::new(&self.path, line, col)));
        }
        self.expect(&TokenKind::Colon, "expected ':' after parameter name")?;
        let ty = self.parse_type()?;
        Ok(Param { mutable, name: pname, ty })
    }

    fn parse_type(&mut self) -> Result<TypeName, MoroError> {
        if self.at(&TokenKind::Fn) {
            self.bump();
            self.expect(&TokenKind::LParen, "expected '(' after 'fn' in function type")?;
            let mut args = Vec::new();
            if !self.at(&TokenKind::RParen) {
                loop {
                    args.push(self.parse_type()?);
                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                }
            }
            self.expect(&TokenKind::RParen, "expected ')' after function type parameters")?;
            self.expect(&TokenKind::Arrow, "expected '->' in function type")?;
            let ret = self.parse_type()?;
            return Ok(TypeName::Fn(args, Box::new(ret)));
        }
        if self.at(&TokenKind::LBracket) {
            self.bump();
            let inner = self.parse_type()?;
            self.expect(&TokenKind::RBracket, "expected ']' in array type")?;
            return Ok(TypeName::Array(Box::new(inner)));
        }
        let t = self.bump();
        match t.kind {
            TokenKind::Ident(s) => match s.as_str() {
                "i32" => Ok(TypeName::I32),
                "i64" => Ok(TypeName::I64),
                "f64" => Ok(TypeName::F64),
                "bool" => Ok(TypeName::Bool),
                "string" => Ok(TypeName::String),
                "Self" => Ok(TypeName::SelfType),
                "Option" => {
                    self.expect(&TokenKind::LBracket, "expected '[' after Option")?;
                    let inner = self.parse_type()?;
                    self.expect(&TokenKind::RBracket, "expected ']' after Option type")?;
                    Ok(TypeName::Option(Box::new(inner)))
                }
                "Result" => {
                    self.expect(&TokenKind::LBracket, "expected '[' after Result")?;
                    let ok = self.parse_type()?;
                    self.expect(&TokenKind::Comma, "expected ',' between Result types")?;
                    let err = self.parse_type()?;
                    self.expect(&TokenKind::RBracket, "expected ']' after Result types")?;
                    Ok(TypeName::Result(Box::new(ok), Box::new(err)))
                }
                "Map" => {
                    self.expect(&TokenKind::LBracket, "expected '[' after Map")?;
                    let k = self.parse_type()?;
                    self.expect(&TokenKind::Comma, "expected ',' between Map types")?;
                    let v = self.parse_type()?;
                    self.expect(&TokenKind::RBracket, "expected ']' after Map types")?;
                    Ok(TypeName::Map(Box::new(k), Box::new(v)))
                }
                _ => {
                    let mut args: Vec<TypeName> = Vec::new();
                    if self.at(&TokenKind::Dot) {
                        // qualified type: module.Type
                        self.bump();
                        let (name, _, _) = self.expect_ident("expected type name after '.'")?;
                        if self.at(&TokenKind::LBracket) {
                            self.bump();
                            if !self.at(&TokenKind::RBracket) {
                                loop {
                                    args.push(self.parse_type()?);
                                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                                }
                            }
                            self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                        }
                        Ok(TypeName::Qualified { module: s, name, args })
                    } else {
                        if self.at(&TokenKind::LBracket) {
                            self.bump();
                            if !self.at(&TokenKind::RBracket) {
                                loop {
                                    args.push(self.parse_type()?);
                                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                                }
                            }
                            self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                        }
                        Ok(TypeName::Named(s, args))
                    }
                }
            },
            other => Err(MoroError::parse(format!("expected type, got {}", other.describe()), Span::new(&self.path, t.line, t.col))),
        }
    }

    fn parse_block(&mut self) -> Result<Block, MoroError> {
        self.expect(&TokenKind::LBrace, "expected '{'")?;
        let mut stmts = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&TokenKind::RBrace, "expected '}'")?;
        Ok(Block { stmts })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, MoroError> {
        if self.at(&TokenKind::Let) { return self.parse_let(); }
        if self.at(&TokenKind::Return) { return self.parse_return(); }
        if self.at(&TokenKind::If) { return self.parse_if(); }
        if self.at(&TokenKind::Loop) { let t = self.bump(); let body = self.parse_block()?; return Ok(Stmt::While { cond: Expr::Bool(true, t.line, t.col), body, line: t.line, col: t.col }); }
        if self.at(&TokenKind::While) { return self.parse_while(); }
        if self.at(&TokenKind::For) { return self.parse_for(); }
        if self.at(&TokenKind::Match) { return self.parse_match(); }
        if self.at(&TokenKind::LBrace) {
            let t = self.peek().clone();
            let block = self.parse_block()?;
            return Ok(Stmt::Block { block, line: t.line, col: t.col });
        }
        if self.at(&TokenKind::Break) {
            let t = self.bump();
            self.expect(&TokenKind::Semicolon, "expected ';' after break")?;
            return Ok(Stmt::Break { line: t.line, col: t.col });
        }
        if self.at(&TokenKind::Continue) {
            let t = self.bump();
            self.expect(&TokenKind::Semicolon, "expected ';' after continue")?;
            return Ok(Stmt::Continue { line: t.line, col: t.col });
        }

        let expr = self.parse_expr()?;
        if self.at(&TokenKind::Eq) || self.at(&TokenKind::PlusEq) || self.at(&TokenKind::MinusEq) || self.at(&TokenKind::StarEq) || self.at(&TokenKind::SlashEq) || self.at(&TokenKind::PercentEq) {
            let op_tok = self.bump();
            let rhs = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "expected ';' after assignment")?;
            let op = match op_tok.kind {
                TokenKind::Eq => None,
                TokenKind::PlusEq => Some(BinaryOp::Add),
                TokenKind::MinusEq => Some(BinaryOp::Sub),
                TokenKind::StarEq => Some(BinaryOp::Mul),
                TokenKind::SlashEq => Some(BinaryOp::Div),
                TokenKind::PercentEq => Some(BinaryOp::Mod),
                _ => None,
            };
            match expr {
                Expr::Ident(name, line, col) => {
                    let value = if let Some(op) = op {
                        Expr::Binary { op, left: Box::new(Expr::Ident(name.clone(), line, col)), right: Box::new(rhs), line: op_tok.line, col: op_tok.col }
                    } else { rhs };
                    return Ok(Stmt::Assign { name, value, line, col });
                }
                Expr::Index { target, index, line, col } => {
                    if op.is_some() {
                        return Err(MoroError::parse("compound assignment (+=, -=, ...) is supported for variables and fields; for indexed targets use `arr[i] = arr[i] + ...`", Span::new(&self.path, op_tok.line, op_tok.col)));
                    }
                    return Ok(Stmt::IndexAssign { target: *target, index: *index, value: rhs, line, col });
                }
                Expr::Field { target, field, line, col } => {
                    if op.is_some() && !is_simple_lvalue_base(&target) {
                        return Err(MoroError::parse("compound assignment on fields supports only simple targets (variable/field chain); use explicit assignment", Span::new(&self.path, op_tok.line, op_tok.col)));
                    }
                    let value = if let Some(op) = op {
                        Expr::Binary {
                            op,
                            left: Box::new(Expr::Field { target: target.clone(), field: field.clone(), line, col }),
                            right: Box::new(rhs),
                            line: op_tok.line,
                            col: op_tok.col,
                        }
                    } else { rhs };
                    return Ok(Stmt::FieldAssign { target: *target, field, value, line, col });
                }
                _ => return Err(MoroError::parse("invalid assignment target", Span::new(&self.path, op_tok.line, op_tok.col))),
            }
        }
        // trailing expression without ';' before '}' is the block value (if-expr branches)
        if !self.at(&TokenKind::RBrace) {
            self.expect(&TokenKind::Semicolon, "expected ';' after expression")?;
        }
        Ok(Stmt::Expr(expr))
    }

    fn parse_let(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::Let, "expected 'let'")?;
        let mutable = if self.at(&TokenKind::Mut) { self.bump(); true } else { false };
        let (name, _, _) = self.expect_ident("expected variable name")?;
        let ty = if self.at(&TokenKind::Colon) { self.bump(); Some(self.parse_type()?) } else { None };
        self.expect(&TokenKind::Eq, "expected '=' in let binding")?;
        let value = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "expected ';' after let binding")?;
        Ok(Stmt::Let { name, mutable, ty, value, line: t.line, col: t.col })
    }

    fn parse_return(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::Return, "expected 'return'")?;
        let value = if self.at(&TokenKind::Semicolon) || self.at(&TokenKind::RBrace) { None } else { Some(self.parse_expr()?) };
        if !self.at(&TokenKind::RBrace) { self.expect(&TokenKind::Semicolon, "expected ';' after return")?; }
        Ok(Stmt::Return { value, line: t.line, col: t.col })
    }

    fn parse_if(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::If, "expected 'if'")?;
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let else_block = if self.at(&TokenKind::Else) {
            self.bump();
            if self.at(&TokenKind::If) {
                let if_stmt = self.parse_if()?;
                Some(Block { stmts: vec![if_stmt] })
            } else {
                Some(self.parse_block()?)
            }
        } else { None };
        Ok(Stmt::If { cond, then_block, else_block, line: t.line, col: t.col })
    }

    fn parse_if_expr(&mut self, kw: Token) -> Result<Expr, MoroError> {
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        if !self.at(&TokenKind::Else) {
            return Err(MoroError::parse(
                "if expression requires an 'else' branch (use an if statement if you don't need a value)",
                Span::new(&self.path, kw.line, kw.col),
            ));
        }
        self.bump(); // else
        let else_block = if self.at(&TokenKind::If) {
            let t = self.bump();
            let nested = self.parse_if_expr(t)?;
            Block { stmts: vec![Stmt::Expr(nested)] }
        } else {
            self.parse_block()?
        };
        Ok(Expr::IfExpr { cond: Box::new(cond), then_block, else_block, line: kw.line, col: kw.col })
    }

    fn parse_while(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::While, "expected 'while'")?;
        let cond = self.parse_expr()?;
        let body = self.parse_block()?;
        Ok(Stmt::While { cond, body, line: t.line, col: t.col })
    }

    fn parse_for(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::For, "expected 'for'")?;
        let (name, _, _) = self.expect_ident("expected loop variable name after 'for'")?;
        self.expect(&TokenKind::In, "expected 'in' in for loop")?;
        let start_or_iter = self.parse_expr()?;
        if self.at(&TokenKind::DotDot) || self.at(&TokenKind::DotDotEq) {
            let inclusive = matches!(self.peek().kind, TokenKind::DotDotEq);
            self.bump();
            let end = self.parse_expr()?;
            let body = self.parse_block()?;
            return Ok(Stmt::ForRange { name, start: start_or_iter, end, inclusive, body, line: t.line, col: t.col });
        }
        let body = self.parse_block()?;
        Ok(Stmt::For { name, iter: start_or_iter, body, line: t.line, col: t.col })
    }

    fn parse_match_guard(&mut self) -> Result<Option<Box<Expr>>, MoroError> {
        if self.at(&TokenKind::If) {
            self.bump();
            Ok(Some(Box::new(self.parse_expr()?)))
        } else {
            Ok(None)
        }
    }

    fn parse_match(&mut self) -> Result<Stmt, MoroError> {
        let t = self.expect(&TokenKind::Match, "expected 'match'")?;
        let expr = self.parse_expr()?;
        self.expect(&TokenKind::LBrace, "expected '{' after match expression")?;
        let save = self.pos;
        let _pat = self.parse_pattern()?;
        let _ = self.parse_match_guard()?;
        self.expect(&TokenKind::FatArrow, "expected '=>' after match pattern")?;
        let body_is_block = self.at(&TokenKind::LBrace);
        self.pos = save;

        if body_is_block {
            let mut arms = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at_eof() {
                let pattern = self.parse_pattern()?;
                let guard = self.parse_match_guard()?;
                self.expect(&TokenKind::FatArrow, "expected '=>' after match pattern")?;
                let body = self.parse_block()?;
                let (line, col) = pat_span(&pattern);
                arms.push(MatchArm { pattern, guard, body, line, col });
                if self.at(&TokenKind::Comma) { self.bump(); }
            }
            self.expect(&TokenKind::RBrace, "expected '}' after match arms")?;
            Ok(Stmt::Match { expr, arms, line: t.line, col: t.col })
        } else {
            let mut arms = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at_eof() {
                let pattern = self.parse_pattern()?;
                let guard = self.parse_match_guard()?;
                self.expect(&TokenKind::FatArrow, "expected '=>' after match pattern")?;
                let body = self.parse_expr()?;
                let (line, col) = pat_span(&pattern);
                arms.push(MatchExprArm { pattern, guard, body, line, col });
                if self.at(&TokenKind::Comma) { self.bump(); }
            }
            self.expect(&TokenKind::RBrace, "expected '}' after match arms")?;
            if self.at(&TokenKind::Semicolon) { self.bump(); }
            Ok(Stmt::Expr(Expr::Match { expr: Box::new(expr), arms, line: t.line, col: t.col }))
        }
    }

    fn parse_pattern(&mut self) -> Result<Pattern, MoroError> {
        let t = self.bump();
        match t.kind {
            TokenKind::Ident(s) if s == "_" => Ok(Pattern::Wildcard(t.line, t.col)),
            TokenKind::Ident(s) if s == "None" && !(self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon))) => Ok(Pattern::None(t.line, t.col)),
            TokenKind::Ident(s) if (s == "Some" || s == "Ok" || s == "Err") && self.at(&TokenKind::LParen) => {
                self.expect(&TokenKind::LParen, "expected '(' in pattern")?;
                let (name, _, _) = self.expect_ident("expected binding name in pattern")?;
                self.expect(&TokenKind::RParen, "expected ')' after pattern binding")?;
                match s.as_str() {
                    "Some" => Ok(Pattern::Some(name, t.line, t.col)),
                    "Ok" => Ok(Pattern::Ok(name, t.line, t.col)),
                    "Err" => Ok(Pattern::Err(name, t.line, t.col)),
                    _ => unreachable!(),
                }
            }
            TokenKind::Ident(s) if self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon)) => {
                self.bump();
                self.bump();
                let (variant, _, _) = self.expect_ident("expected variant name after '::' in pattern")?;
                let mut fields = Vec::new();
                if self.at(&TokenKind::LParen) {
                    self.bump();
                    if !self.at(&TokenKind::RParen) {
                        loop {
                            if self.at(&TokenKind::RParen) { break; }
                            fields.push(self.parse_pattern()?);
                            if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                        }
                    }
                    self.expect(&TokenKind::RParen, "expected ')' after enum pattern fields")?;
                }
                Ok(Pattern::Enum { enum_name: s, variant, fields, line: t.line, col: t.col })
            }
            TokenKind::Ident(s) if self.at(&TokenKind::LBrace) => {
                self.parse_struct_pattern(s, t.line, t.col)
            }
            TokenKind::Ident(s) if self.at(&TokenKind::Dot)
                && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Ident(_)))
                && matches!(self.tokens.get(self.pos + 2).map(|x| &x.kind), Some(TokenKind::Colon))
                && matches!(self.tokens.get(self.pos + 3).map(|x| &x.kind), Some(TokenKind::Colon)) => {
                self.bump();
                let (ename, _, _) = self.expect_ident("expected enum name after '.' in pattern")?;
                self.bump();
                self.bump();
                let (variant, _, _) = self.expect_ident("expected variant name after '::' in pattern")?;
                let mut fields = Vec::new();
                if self.at(&TokenKind::LParen) {
                    self.bump();
                    if !self.at(&TokenKind::RParen) {
                        loop {
                            if self.at(&TokenKind::RParen) { break; }
                            fields.push(self.parse_pattern()?);
                            if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                        }
                    }
                    self.expect(&TokenKind::RParen, "expected ')' after enum pattern fields")?;
                }
                Ok(Pattern::Enum { enum_name: format!("{}::{}", s, ename), variant, fields, line: t.line, col: t.col })
            }
            TokenKind::Ident(s) if self.at(&TokenKind::Dot)
                && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Ident(_)))
                && matches!(self.tokens.get(self.pos + 2).map(|x| &x.kind), Some(TokenKind::LBrace)) => {
                self.bump();
                let (m, _, _) = self.expect_ident("expected type name after '.' in pattern")?;
                self.parse_struct_pattern(format!("{}::{}", s, m), t.line, t.col)
            }
            TokenKind::Ident(s) => Ok(Pattern::Bind(s, t.line, t.col)),
            TokenKind::Int(n) => Ok(Pattern::Int(n, t.line, t.col)),
            TokenKind::String(s) => Ok(Pattern::Str(s, t.line, t.col)),
            TokenKind::Bool(b) => Ok(Pattern::Bool(b, t.line, t.col)),
            TokenKind::Minus => {
                let nt = self.bump();
                match nt.kind {
                    TokenKind::Int(n) => Ok(Pattern::Int(n.wrapping_neg(), t.line, t.col)),
                    other => Err(MoroError::parse(format!("expected integer literal after '-' in pattern, got {}", other.describe()), Span::new(&self.path, nt.line, nt.col))),
                }
            }
            other => Err(MoroError::parse(format!("expected match pattern, got {}", other.describe()), Span::new(&self.path, t.line, t.col))),
        }
    }

    fn parse_struct_pattern(&mut self, name: String, line: usize, col: usize) -> Result<Pattern, MoroError> {
        self.expect(&TokenKind::LBrace, "expected '{' in struct pattern")?;
        let mut fields = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) { self.bump(); break; }
            if self.at_eof() {
                let bad = self.peek().clone();
                return Err(MoroError::parse("expected '}' after struct pattern".to_string(), Span::new(&self.path, bad.line, bad.col)));
            }
            if self.at(&TokenKind::DotDot) {
                self.bump();
                if self.at(&TokenKind::Comma) { self.bump(); }
                continue;
            }
            let (fname, fl, fc) = self.expect_ident("expected field name in struct pattern")?;
            let sub = if self.at(&TokenKind::Colon) {
                self.bump();
                self.parse_pattern()?
            } else {
                Pattern::Bind(fname.clone(), fl, fc)
            };
            fields.push((fname, sub));
            if self.at(&TokenKind::Comma) { self.bump(); }
        }
        Ok(Pattern::Struct { name, fields, line, col })
    }

    fn parse_expr(&mut self) -> Result<Expr, MoroError> { self.parse_or() }

    fn parse_or(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_and()?;
        while matches!(self.peek().kind, TokenKind::PipePipe) {
            let t = self.bump();
            let right = self.parse_and()?;
            expr = Expr::Binary { op: BinaryOp::Or, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_equality()?;
        while matches!(self.peek().kind, TokenKind::AmpAmp) {
            let t = self.bump();
            let right = self.parse_equality()?;
            expr = Expr::Binary { op: BinaryOp::And, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_equality(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_comparison()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => BinaryOp::Eq,
                TokenKind::BangEq => BinaryOp::NotEq,
                _ => break,
            };
            let t = self.bump();
            let right = self.parse_comparison()?;
            expr = Expr::Binary { op, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_comparison(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_term()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::LtEq => BinaryOp::LtEq,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::GtEq => BinaryOp::GtEq,
                _ => break,
            };
            let t = self.bump();
            let right = self.parse_term()?;
            expr = Expr::Binary { op, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_term(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_factor()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            let t = self.bump();
            let right = self.parse_factor()?;
            expr = Expr::Binary { op, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_factor(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => break,
            };
            let t = self.bump();
            let right = self.parse_unary()?;
            expr = Expr::Binary { op, left: Box::new(expr), right: Box::new(right), line: t.line, col: t.col };
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, MoroError> {
        match self.peek().kind {
            TokenKind::Minus => {
                let t = self.bump();
                let expr = self.parse_unary()?;
                Ok(Expr::Unary { op: UnaryOp::Neg, expr: Box::new(expr), line: t.line, col: t.col })
            }
            TokenKind::Bang => {
                let t = self.bump();
                let expr = self.parse_unary()?;
                Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(expr), line: t.line, col: t.col })
            }
            _ => self.parse_call(),
        }
    }

    fn parse_call(&mut self) -> Result<Expr, MoroError> {
        let mut expr = self.parse_primary()?;

        // Qualified enum construct: module.EnumName::Variant(args), optionally module.EnumName[Args]::Variant(args)
        if let Expr::Ident(mname, mline, mcol) = &expr.clone()
            && self.at(&TokenKind::Dot)
        {
                let save_q = self.pos;
                self.bump(); // dot
                if let TokenKind::Ident(ename) = self.peek().kind.clone() {
                    self.bump();
                    let mut type_args: Vec<TypeName> = Vec::new();
                    if self.at(&TokenKind::LBracket) {
                        let save_b = self.pos;
                        let parsed = (|| -> Result<Vec<TypeName>, MoroError> {
                            self.bump();
                            let mut a: Vec<TypeName> = Vec::new();
                            if !self.at(&TokenKind::RBracket) {
                                loop {
                                    a.push(self.parse_type()?);
                                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                                }
                            }
                            self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                            Ok(a)
                        })();
                        match parsed {
                            Ok(a) if self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon)) => { type_args = a; }
                            _ => { self.pos = save_b; }
                        }
                    }
                    if self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon)) {
                        self.bump();
                        self.bump();
                        let (variant, _, _) = self.expect_ident("expected variant name after '::'")?;
                        let mut fields = Vec::new();
                        if self.at(&TokenKind::LParen) {
                            self.bump();
                            if !self.at(&TokenKind::RParen) {
                                loop { if self.at(&TokenKind::RParen) { break; } fields.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                            }
                            self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                        }
                        expr = Expr::EnumConstruct { enum_name: format!("{}::{}", mname, ename), variant, type_args, fields, line: *mline, col: *mcol };
                    } else {
                        self.pos = save_q;
                    }
                } else {
                    self.pos = save_q;
                }
        }

        // Enum construct: EnumName::Variant or EnumName::Variant(args), optionally EnumName[Args]::Variant(args)
        if let Expr::Ident(ename, eline, ecol) = &expr.clone() {
            let save = self.pos;
            let mut type_args: Vec<TypeName> = Vec::new();
            if self.at(&TokenKind::LBracket) {
                let parsed = (|| -> Result<Vec<TypeName>, MoroError> {
                    self.bump();
                    let mut a: Vec<TypeName> = Vec::new();
                    if !self.at(&TokenKind::RBracket) {
                        loop {
                            a.push(self.parse_type()?);
                            if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                        }
                    }
                    self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                    Ok(a)
                })();
                match parsed {
                    Ok(a) if self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon)) => { type_args = a; }
                    _ => { self.pos = save; }
                }
            }
            if self.at(&TokenKind::Colon) && matches!(self.tokens.get(self.pos + 1).map(|x| &x.kind), Some(TokenKind::Colon)) {
                self.bump();
                self.bump();
                let (variant, _, _) = self.expect_ident("expected variant name after '::'")?;
                let mut fields = Vec::new();
                if self.at(&TokenKind::LParen) {
                    self.bump();
                    if !self.at(&TokenKind::RParen) {
                        loop { if self.at(&TokenKind::RParen) { break; } fields.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                    }
                    self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                }
                expr = Expr::EnumConstruct { enum_name: ename.clone(), variant, type_args, fields, line: *eline, col: *ecol };
            }
        }

        // Struct literal: Ident { ... } or module.Type { ... } or call
        if let Expr::Ident(name, line, col) = &expr.clone() {
            if self.at(&TokenKind::Dot) {
                // could be module.Type { } or module.fn() or just field - handled in postfix; but handle module.Type{} here
                let save = self.pos;
                self.bump(); // dot
                if let TokenKind::Ident(tname) = self.peek().kind.clone() {
                    let tname_tok = self.bump();
                    let mut type_args: Vec<TypeName> = Vec::new();
                    if self.at(&TokenKind::LBracket) {
                        let save2 = self.pos;
                        let parsed = (|| -> Result<Vec<TypeName>, MoroError> {
                            self.bump();
                            let mut a: Vec<TypeName> = Vec::new();
                            if !self.at(&TokenKind::RBracket) {
                                loop {
                                    a.push(self.parse_type()?);
                                    if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                                }
                            }
                            self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                            Ok(a)
                        })();
                        match parsed {
                            Ok(a) if self.at(&TokenKind::LBrace) && self.looks_like_struct_lit(&tname) => { type_args = a; }
                            _ => { self.pos = save2; }
                        }
                    }
                    if self.at(&TokenKind::LBrace) && self.looks_like_struct_lit(&tname) {
                        self.bump(); // {
                        let mut fields = Vec::new();
                        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
                            let (fname, fl, fc) = self.expect_ident("expected field name in struct literal")?;
                            let fval = if self.at(&TokenKind::Colon) {
                                self.bump();
                                self.parse_expr()?
                            } else {
                                // shorthand init: `Point { x, y }` means `x: x, y: y`
                                Expr::Ident(fname.clone(), fl, fc)
                            };
                            fields.push((fname, fval));
                            if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                        }
                        self.expect(&TokenKind::RBrace, "expected '}' after struct literal")?;
                        expr = Expr::StructLit { module: Some(name.clone()), name: tname, type_args, fields, line: tname_tok.line, col: tname_tok.col };
                    } else if self.at(&TokenKind::LParen) {
                        // could be module.fn(...) or Type.static_method(...) - parse as MethodCall on Ident; resolve later
                        self.bump(); // (
                        let mut args = Vec::new();
                        if !self.at(&TokenKind::RParen) {
                            loop { if self.at(&TokenKind::RParen) { break; } args.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                        }
                        self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                        expr = Expr::MethodCall { target: Box::new(Expr::Ident(name.clone(), *line, *col)), method: tname, args, line: tname_tok.line, col: tname_tok.col };
                    } else {
                        self.pos = save; // not module.type/fn, treat as field access in postfix
                    }
                } else {
                    self.pos = save;
                }
            }
            // plain Ident cases after possible module handling
            if let Expr::Ident(name2, line2, col2) = &expr.clone() {
                let mut type_args: Vec<TypeName> = Vec::new();
                if self.at(&TokenKind::LBracket) {
                    let save2 = self.pos;
                    let parsed = (|| -> Result<Vec<TypeName>, MoroError> {
                        self.bump();
                        let mut a: Vec<TypeName> = Vec::new();
                        if !self.at(&TokenKind::RBracket) {
                            loop {
                                a.push(self.parse_type()?);
                                if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                            }
                        }
                        self.expect(&TokenKind::RBracket, "expected ']' after type arguments")?;
                        Ok(a)
                    })();
                    match parsed {
                        Ok(a) if self.at(&TokenKind::LBrace) && self.looks_like_struct_lit(name2) => { type_args = a; }
                        _ => { self.pos = save2; }
                    }
                }
                if self.at(&TokenKind::LBrace) && !matches!(name2.as_str(), "None" | "Some" | "Ok" | "Err") && self.looks_like_struct_lit(name2) {
                    self.bump(); // {
                    let mut fields = Vec::new();
                    while !self.at(&TokenKind::RBrace) && !self.at_eof() {
                        let (fname, fl, fc) = self.expect_ident("expected field name in struct literal")?;
                        let fval = if self.at(&TokenKind::Colon) {
                            self.bump();
                            self.parse_expr()?
                        } else {
                            // shorthand init: `Point { x, y }` means `x: x, y: y`
                            Expr::Ident(fname.clone(), fl, fc)
                        };
                        fields.push((fname, fval));
                        if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                    }
                    self.expect(&TokenKind::RBrace, "expected '}' after struct literal")?;
                    expr = Expr::StructLit { module: None, name: name2.clone(), type_args, fields, line: *line2, col: *col2 };
                } else if self.at(&TokenKind::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    if !self.at(&TokenKind::RParen) {
                        loop { if self.at(&TokenKind::RParen) { break; } args.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                    }
                    self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                    expr = Expr::Call { module: None, callee: name2.clone(), args, line: *line2, col: *col2 };
                } else if name2 == "None" {
                    expr = Expr::Call { module: None, callee: "None".to_string(), args: vec![], line: *line2, col: *col2 };
                }
            }
            let _ = (line, col);
        }

        loop {
            if self.at(&TokenKind::LBracket) {
                let lb = self.bump();
                let index = self.parse_expr()?;
                self.expect(&TokenKind::RBracket, "expected ']' after index")?;
                expr = Expr::Index { target: Box::new(expr), index: Box::new(index), line: lb.line, col: lb.col };
            } else if self.at(&TokenKind::Dot) {
                let dt = self.bump();
                let (field, _, _) = self.expect_ident("expected field/method name after '.'")?;
                if self.at(&TokenKind::LParen) {
                    // method call: obj.method(...)
                    self.bump();
                    let mut args = Vec::new();
                    if !self.at(&TokenKind::RParen) {
                        loop { if self.at(&TokenKind::RParen) { break; } args.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                    }
                    self.expect(&TokenKind::RParen, "expected ')' after method arguments")?;
                    expr = Expr::MethodCall { target: Box::new(expr), method: field, args, line: dt.line, col: dt.col };
                } else {
                    expr = Expr::Field { target: Box::new(expr), field, line: dt.line, col: dt.col };
                }
            } else if self.at(&TokenKind::Question) {
                let qt = self.bump();
                expr = Expr::Try { expr: Box::new(expr), line: qt.line, col: qt.col };
            } else if self.at(&TokenKind::LParen) {
                let lt = self.bump();
                let mut args = Vec::new();
                if !self.at(&TokenKind::RParen) {
                    loop { if self.at(&TokenKind::RParen) { break; } args.push(self.parse_expr()?); if self.at(&TokenKind::Comma) { self.bump(); } else { break; } }
                }
                self.expect(&TokenKind::RParen, "expected ')' after arguments")?;
                expr = Expr::Invoke { callee: Box::new(expr), args, line: lt.line, col: lt.col };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_match_expr_body(&mut self, kw: Token) -> Result<Expr, MoroError> {
        let expr = self.parse_expr()?;
        self.expect(&TokenKind::LBrace, "expected '{' after match expression")?;
        let mut arms = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at_eof() {
            let pattern = self.parse_pattern()?;
            let guard = self.parse_match_guard()?;
            self.expect(&TokenKind::FatArrow, "expected '=>' after match pattern")?;
            let body = if self.at(&TokenKind::LBrace) {
                let bl = self.tokens[self.pos].line;
                let bc = self.tokens[self.pos].col;
                Expr::Block { block: self.parse_block()?, line: bl, col: bc }
            } else {
                self.parse_expr()?
            };
            let (line, col) = pat_span(&pattern);
            arms.push(MatchExprArm { pattern, guard, body, line, col });
            if self.at(&TokenKind::Comma) { self.bump(); }
        }
        self.expect(&TokenKind::RBrace, "expected '}' after match arms")?;
        Ok(Expr::Match { expr: Box::new(expr), arms, line: kw.line, col: kw.col })
    }

    fn parse_lambda(&mut self, t: Token) -> Result<Expr, MoroError> {
        let (line, col) = (t.line, t.col);
        self.expect(&TokenKind::LParen, "expected '(' after 'fn'")?;
        let mut params = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                params.push(self.parse_param(false, None)?);
                if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
            }
        }
        self.expect(&TokenKind::RParen, "expected ')' after lambda parameters")?;
        let ret_ty = if self.at(&TokenKind::Arrow) { self.bump(); Some(self.parse_type()?) } else { None };
        let mut body = self.parse_block()?.stmts;
        desugar_tail_return(&mut body, &ret_ty);
        Ok(Expr::Lambda { params, ret_ty, body, line, col })
    }

    fn parse_primary(&mut self) -> Result<Expr, MoroError> {
        let t = self.bump();
        match t.kind {
            TokenKind::Int(n) => Ok(Expr::Int(n, t.line, t.col)),
            TokenKind::Float(n) => Ok(Expr::Float(n, t.line, t.col)),
            TokenKind::Bool(b) => Ok(Expr::Bool(b, t.line, t.col)),
            TokenKind::String(s) => Ok(Expr::String(s, t.line, t.col)),
            TokenKind::InterpolatedString(parts) => {
                let mut ast_parts = Vec::new();
                for p in parts {
                    match p {
                        crate::token::InterpPart::Lit(s) => ast_parts.push(InterpPart::Lit(s)),
                        crate::token::InterpPart::Expr(toks) => {
                            let e = parse_expr_from_tokens(&toks, &self.path)?;
                            ast_parts.push(InterpPart::Expr(Box::new(e)));
                        }
                    }
                }
                Ok(Expr::InterpolatedString(ast_parts, t.line, t.col))
            }
            TokenKind::Ident(s) => Ok(Expr::Ident(s, t.line, t.col)),
            TokenKind::SelfKw => Ok(Expr::SelfVal(t.line, t.col)),
            TokenKind::Fn => self.parse_lambda(t),
            TokenKind::Match => self.parse_match_expr_body(t),
            TokenKind::If => self.parse_if_expr(t),
            TokenKind::LParen => {
                let e = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "expected ')'")?;
                Ok(Expr::Group(Box::new(e)))
            }
            TokenKind::LBracket => {
                let mut elements = Vec::new();
                if !self.at(&TokenKind::RBracket) {
                    loop {
                        if self.at(&TokenKind::RBracket) { break; } elements.push(self.parse_expr()?);
                        if self.at(&TokenKind::Comma) { self.bump(); } else { break; }
                    }
                }
                self.expect(&TokenKind::RBracket, "expected ']' after array literal")?;
                Ok(Expr::Array { elements, line: t.line, col: t.col })
            }
            other => Err(MoroError::parse(format!("expected expression, got {}", other.describe()), Span::new(&self.path, t.line, t.col))),
        }
    }
}

fn pat_span(p: &Pattern) -> (usize, usize) {
    match p {
        Pattern::Wildcard(l,c)|Pattern::None(l,c)|Pattern::Some(_,l,c)|Pattern::Ok(_,l,c)|Pattern::Err(_,l,c)|Pattern::Int(_,l,c)|Pattern::Str(_,l,c)|Pattern::Bool(_,l,c)|Pattern::Bind(_,l,c) => (*l,*c),
        Pattern::Enum { line, col, .. } => (*line, *col),
        Pattern::Struct { line, col, .. } => (*line, *col),
    }
}

fn is_simple_lvalue_base(expr: &Expr) -> bool {
    match expr {
        Expr::Ident(_, _, _) | Expr::SelfVal(_, _) => true,
        Expr::Field { target, .. } => is_simple_lvalue_base(target),
        _ => false,
    }
}
