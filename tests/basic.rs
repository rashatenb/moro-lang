use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn run_moro(src: &str) -> std::process::Output {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn run_moro_bcrun(src: &str) -> std::process::Output {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcrun")
        .arg(&file)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn check_moro(src: &str) -> Result<(), String> {
    moro::check(src, "test.moro").map_err(|e| e.to_string())
}

#[test]
fn match_expr_block_arm_type_mismatch() {
    let src = r#"
fn main() {
    let r = match 1 {
        1 => { "text" },
        _ => { 42 },
    };
    print(r);
}
"#;
    let err = check_moro(src).unwrap_err();
    assert!(err.contains("match arm type mismatch"), "unexpected: {}", err);
    let out = run_moro(src);
    assert!(!out.status.success());
}

#[test]
fn v17_string_builtins_errors() {
    let e1 = check_moro("fn main() { print(to_upper(42)); }").unwrap_err();
    assert!(e1.contains("expects string"), "{}", e1);
    let e2 = check_moro(r#"fn main() { print(repeat("a", "b")); }"#).unwrap_err();
    assert!(e2.contains("expects integer count"), "{}", e2);
    let out = run_moro(r#"fn main() { print(repeat("ab", -1)); }"#);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("non-negative"), "{}", err);
}

#[test]
fn polish_repeat_i32_and_case() {
    let out = run_moro(r#"
fn main() {
    let m: i32 = 3;
    print(repeat("ab", m));
    print(to_upper("Hello"));
    print(to_lower("HeLLo"));
}
"#);
    assert!(out.status.success(), "{:?}", String::from_utf8_lossy(&out.stderr));
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(s.trim(), "ababab\nHELLO\nhello");
}

#[test]
fn polish_div_overflow_and_zero() {
    let out = run_moro("fn main() { let a: i32 = -2147483647 - 1; let m: i32 = -1; print(a / m); }\n");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2147483648");
    let out = run_moro("fn main() { print(1 / 0); }\n");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("division by zero"));
}

#[test]
fn polish_i32_ann_add_and_neg() {
    let out = run_moro(
        r#"fn main() {
    let a: i32 = 2147483647;
    let b: i32 = 1;
    let m: i32 = -2147483647 - 1;
    let r: i32 = a + b;
    print(r);
    print(-m);
}
"#,
    );
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(s.trim(), "2147483648\n2147483648", "stdout: {s}");
}

#[test]
fn polish_i32_neg_abs_promote() {
    let out = run_moro(
        r#"fn main() {
    let m: i32 = -2147483647 - 1;
    print(-m);
    print(abs(m));
}
"#,
    );
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(s.trim(), "2147483648\n2147483648", "stdout: {s}");
}

#[test]
fn hello() {
    let out = run_moro(r#"
fn main() {
    print("Hello");
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Hello");
}

#[test]
fn arithmetic() {
    let out = run_moro(r#"
fn main() {
    let x: i32 = 2;
    let y: i32 = 3;
    print(x + y * 2);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "8");
}

#[test]
fn if_while() {
    let out = run_moro(r#"
fn main() {
    let mut x: i32 = 0;
    let mut i: i32 = 0;
    while i < 5 {
        x = x + i;
        i = i + 1;
    }
    if x == 10 {
        print("ok");
    } else {
        print("bad");
    }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
}

#[test]
fn functions() {
    let out = run_moro(r#"
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}
fn main() {
    print(add(20, 22));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "42");
}

#[test]
fn type_mismatch_rejected() {
    let err = check_moro(r#"
fn main() {
    let x: i32 = "oops";
}
"#).unwrap_err();
    assert!(err.contains("TypeError") || err.contains("type mismatch"), "{}", err);
}

#[test]
fn immutable_assign_rejected() {
    let err = check_moro(r#"
fn main() {
    let x: i32 = 1;
    x = 2;
}
"#).unwrap_err();
    assert!(err.contains("immutable"), "{}", err);
}

#[test]
fn missing_main_rejected() {
    let err = check_moro(r#"
fn add(a: i32, b: i32) -> i32 { return a + b; }
"#).unwrap_err();
    assert!(err.contains("main"), "{}", err);
}

#[test]
fn string_move_runtime() {
    let out = run_moro(r#"
fn main() {
    let s: string = "hi";
    let t: string = s;
    print(t);
    print(s);
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("moved value") || stderr.contains("use of moved"), "{}", stderr);
}

#[test]
fn loop_move_reuse_rejected() {
    let err = check_moro(r#"
fn consume(s: string) -> i64 { let t: string = s; return len(t); }
fn main() {
    let mut s: string = "hello";
    for i in 0..3 {
        let n: i64 = consume(s);
        print(n);
    }
}
"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
}

#[test]
fn map_remove_immutable_rejected() {
    let err = check_moro(r#"
fn main() {
    let m: Map[string, i64] = map_new();
    let old = map_remove(m, "a");
    print(old);
}
"#).unwrap_err();
    assert!(err.contains("immutable"), "{}", err);
}

#[test]
fn loop_move_reassign_ok() {
    let out = run_moro(r#"
fn consume(s: string) -> i64 { return len(s); }
fn main() {
    let mut s: string = "hello";
    for i in 0..3 {
        let n: i64 = consume(s);
        print(n);
        s = "x";
    }
    print(s);
}
"#);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.replace("\r\n", "\n"), "5\n1\n1\nx\n");
}

#[test]
fn borrow_read_reuse_ok() {
    let src = r#"
fn consume(s: string) -> i64 { return len(s); }
fn main() {
    let s: string = "hello";
    print(consume(s));
    print(consume(s));
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "5\n5\nhello\n");
    }
}

#[test]
fn borrow_read_loop_ok() {
    let src = r#"
fn total(a: [i64]) -> i64 {
    let mut s: i64 = 0;
    for x in a { s += x; }
    return s;
}
fn main() {
    let a: [i64] = [1, 2, 3];
    for i in 0..2 { print(total(a)); }
    print(len(a));
    print(a[0]);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "6\n6\n3\n1\n");
    }
}

#[test]
fn borrow_binary_operand_reuse_ok() {
    let src = r#"
fn main() {
    let s: string = "hi";
    print(s + "!");
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "hi!\nhi\n");
    }
}

#[test]
fn borrow_group_operand_reuse_ok() {
    let src = r#"
fn main() {
    let s: string = "hi";
    print((s) + "!");
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "hi!\nhi\n");
    }
}

#[test]
fn borrow_interp_part_reuse_ok() {
    let src = r#"
fn main() {
    let s = "hi";
    print(f"val={s}");
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "val=hi\nhi\n");
    }
}

#[test]
fn borrow_ifexpr_branches_ok() {
    let src = r#"
fn consume(s: string) -> string { return s; }
fn main() {
    let s = "hi";
    let t = if true { consume(s) } else { s };
    print(t);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "hi\n");
    }
}

#[test]
fn borrow_match_scrutinee_reuse_ok() {
    let src = r#"
fn main() {
    let s = "hi";
    match s { _ => { print(s); } }
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "hi\nhi\n");
    }
}

#[test]
fn borrow_match_scrutinee_param_readonly() {
    let src = r#"
fn count(s: string) -> i64 {
    let mut n: i64 = 0;
    match s {
        "hi" => { n = 1; }
        _ => { n = 2; }
    }
    return n;
}
fn main() {
    let s: string = "hi";
    print(count(s));
    print(s);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "1\nhi\n");
    }
}

#[test]
fn borrow_try_readonly_arg_reuse_ok() {
    let src = r#"
fn shout(s: string) -> string { return s + "!"; }
fn via_try(r: Result[string, string]) -> Result[string, string] {
    let s: string = shout(r?);
    return Ok(s);
}
fn main() {
    let r: Result[string, string] = Ok("hi");
    print(via_try(r));
    match r {
        Ok(s) => { print(s); }
        Err(e) => { print(e); }
    }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "Ok(hi!)\nhi\n");
    }
}

#[test]
fn borrow_try_consumed_still_moves() {
    let err = check_moro(r#"
fn f(r: Result[string, string]) -> Result[string, string] {
    let s: string = r?;
    return Ok(s);
}
fn main() {
    let r: Result[string, string] = Ok("hi");
    match f(r) {
        Ok(s) => { print(s); }
        Err(e) => { print(e); }
    }
    match r {
        Ok(s) => { print(s); }
        Err(e) => { print(e); }
    }
}
"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
}

#[test]
fn borrow_join_reuse_ok() {
    let src = r#"
fn main() {
    let a: [string] = ["x", "y"];
    print(join(a, "-"));
    print(a);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "x-y\n[x, y]\n");
    }
}

#[test]
fn borrow_assert_msg_reuse_ok() {
    let src = r#"
fn main() {
    let p: string = "m";
    assert(true, p);
    print(p);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "m\n");
    }
}

#[test]
fn assert_msg_evaluated_eagerly() {
    let src = r#"
fn m() -> string { print("MSG"); return "x"; }
fn main() {
    assert(true, m());
    print("done");
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "MSG\ndone\n");
    }
}

#[test]
fn unwrap_or_default_evaluated_eagerly() {
    let src = r#"
fn d() -> i64 { print("D"); return 9; }
fn main() {
    let o: Option[i64] = Some(1);
    print(unwrap_or(o, d()));
    let n: Option[i64] = None;
    print(unwrap_or(n, d()));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "D\n1\nD\n9\n");
    }
}

#[test]
fn ok_or_err_evaluated_eagerly() {
    let src = r#"
fn e() -> string { print("E"); return "missing"; }
fn main() {
    let a: Option[i64] = Some(1);
    let r = ok_or(a, e());
    match r { Ok(v) => print(v), Err(x) => print(x) }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "E\n1\n");
    }
}

#[test]
fn borrow_consumed_still_moves() {
    let err = check_moro(r#"
fn id(a: [i64]) -> [i64] { return a; }
fn main() {
    let a: [i64] = [1, 2, 3];
    let b: [i64] = id(a);
    print(len(a));
}
"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
}

#[test]
fn borrow_moved_var_rejected() {
    let err = check_moro(r#"
fn show(s: string) -> i64 { return len(s); }
fn main() {
    let s: string = "hi";
    let t: string = s;
    print(show(s));
}
"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
}

#[test]
fn borrow_mutating_param_moves() {
    let err = check_moro(r#"
fn bump(mut a: [i64]) -> i64 { a.push(9); return len(a); }
fn main() {
    let a: [i64] = [1, 2];
    print(bump(a));
    print(len(a));
}
"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
}

#[test]
fn borrow_method_receiver_ok() {
    let src = r#"
struct P { x: i32, y: i32 }
impl P {
    fn sum(self) -> i32 { return self.x + self.y; }
}
fn main() {
    let p: P = P { x: 2, y: 3 };
    print(p.sum());
    print(p.sum());
    print(p.x);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), "5\n5\n2\n");
    }
}

#[test]
fn break_continue() {
    let out = run_moro(r#"
fn main() {
    let mut i: i32 = 0;
    let mut sum: i32 = 0;
    while i < 10 {
        i = i + 1;
        if i == 5 { continue; }
        if i == 8 { break; }
        sum = sum + i;
    }
    print(sum);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "23");
}

#[test]
fn runtime_error_has_span() {
    let out = run_moro(r#"
fn main() {
    let x: i32 = 1;
    let y: i32 = 0;
    print(x / y);
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("RuntimeError"), "{}", stderr);
    assert!(stderr.contains("division by zero"), "{}", stderr);
    assert!(stderr.contains(".moro:"), "{}", stderr);
}

#[test]
fn arrays_basic() {
    let out = run_moro(r#"
fn main() {
    let mut a: [i32] = [10, 20, 30];
    print(a[0]);
    print(a[1]);
    a[2] = 99;
    print(a[2]);
    print(len(a));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "10\n20\n99\n3");
}

#[test]
fn array_bounds_checked() {
    let out = run_moro(r#"
fn main() {
    let a: [i32] = [1, 2, 3];
    print(a[3]);
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("index out of bounds"), "{}", stderr);
    assert!(stderr.contains(".moro:"), "{}", stderr);
}

#[test]
fn array_move_checked() {
    let out = run_moro(r#"
fn main() {
    let a: [i32] = [1, 2];
    let b: [i32] = a;
    print(b[0]);
    print(len(a));
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("moved value") || stderr.contains("use of moved"), "{}", stderr);
}


#[test]
fn struct_basic() {
    let out = run_moro(r#"
struct Point { x: i32, y: i32 }
fn main() {
    let p: Point = Point { x: 10, y: 20 };
    print(p.x);
    print(p.y);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "10\n20");
}

#[test]
fn struct_field_assign() {
    let out = run_moro(r#"
struct Point { x: i32, y: i32 }
fn main() {
    let mut p: Point = Point { x: 1, y: 2 };
    p.x = 42;
    print(p.x);
    print(p.y);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "42\n2");
}

#[test]
fn struct_move_checked() {
    let out = run_moro(r#"
struct Point { x: i32, y: i32 }
fn main() {
    let p: Point = Point { x: 1, y: 2 };
    let q: Point = p;
    print(q.x);
    print(p.x);
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("moved value") || stderr.contains("use of moved"), "{}", stderr);
}

#[test]
fn struct_immutable_assign_rejected() {
    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
fn main() {
    let p: Point = Point { x: 1, y: 2 };
    p.x = 3;
}
"#).unwrap_err();
    assert!(err.contains("immutable"), "{}", err);
}

#[test]
fn struct_missing_field_rejected() {
    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
fn main() {
    let p: Point = Point { x: 1 };
}
"#).unwrap_err();
    assert!(err.contains("missing field"), "{}", err);
}

#[test]
fn option_match_basic() {
    let out = run_moro(r#"
fn maybe(x: i32) -> Option[i32] {
    if x > 0 { return Some(x); }
    return None;
}
fn main() {
    let a: Option[i32] = maybe(5);
    match a {
        Some(v) => { print(v); },
        None => { print("none"); },
    }
    let b: Option[i32] = maybe(0);
    match b {
        Some(v) => { print(v); },
        None => { print("none"); },
    }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\nnone");
}

#[test]
fn result_match_basic() {
    let out = run_moro(r#"
fn parse(ok: bool) -> Result[i32, string] {
    if ok { return Ok(42); }
    return Err("bad");
}
fn main() {
    let r1: Result[i32, string] = parse(true);
    match r1 {
        Ok(v) => { print(v); },
        Err(e) => { print(e); },
    }
    let r2: Result[i32, string] = parse(false);
    match r2 {
        Ok(v) => { print(v); },
        Err(e) => { print(e); },
    }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "42\nbad");
}

#[test]
fn match_exhaustiveness_rejected() {
    let err = check_moro(r#"
fn main() {
    let x: Option[i32] = Some(1);
    match x {
        Some(v) => { print(v); },
    }
}
"#).unwrap_err();
    assert!(err.contains("non-exhaustive"), "{}", err);
}

#[test]
fn match_guard_basic() {
    let src = r#"
fn main() {
    let x: i64 = 5;
    match x {
        n if n > 10 => { print("big"); }
        n if n > 0 => { print(n); }
        _ => { print("other"); }
    }
    let y = match 7 {
        n if n > 10 => "big",
        n => "small"
    };
    print(y);
    let z = match 3 {
        3 if 1 == 2 => 10,
        3 => 20,
        _ => 30
    };
    print(z);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "5\nsmall\n20");
    }
    // a guarded arm alone is not exhaustive
    let err = check_moro(r#"
fn main() {
    let x: i64 = 5;
    match x {
        n if n > 0 => { print(n); }
    }
}
"#).unwrap_err();
    assert!(err.contains("non-exhaustive"), "{}", err);
}

#[test]
fn option_move_checked() {
    let err = check_moro(r#"
fn main() {
    let x: Option[string] = Some("hi");
    let y: Option[string] = x;
    match x {
        Some(v) => { print(v); },
        None => { print("none"); },
    }
}
"#).unwrap_err();
    assert!(err.contains("moved value") || err.contains("use of moved"), "{}", err);
}

#[test]
fn clone_keeps_source() {
    let out = run_moro(r#"
fn main() {
    let s: string = "hi";
    let t: string = clone(s);
    print(s);
    print(t);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "hi\nhi");
}

#[test]
fn clone_struct_noncopy_field() {
    let out = run_moro(r#"
struct User { name: string, age: i32 }
fn main() {
    let u: User = User { name: "Ann", age: 30 };
    let n: string = clone(u.name);
    print(n);
    print(u.name);
    print(u.age);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "Ann\nAnn\n30");
}

#[test]
fn print_does_not_move() {
    let out = run_moro(r#"
fn main() {
    let s: string = "ok";
    print(s);
    print(s);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "ok\nok");
}

#[test]
fn push_pop_array() {
    let out = run_moro(r#"
fn main() {
    let mut a: [i32] = [1, 2];
    push(a, 3);
    print(len(a));
    let v: Option[i32] = pop(a);
    match v {
        Some(x) => { print(x); },
        None => { print("none"); },
    }
    print(len(a));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "3\n3\n2");
}

#[test]
fn pop_empty_returns_none() {
    let out = run_moro(r#"
fn main() {
    let mut a: [i32] = [];
    let v: Option[i32] = pop(a);
    match v {
        Some(x) => { print(x); },
        None => { print("none"); },
    }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "none");
}

#[test]
fn option_copy_i32() {
    let out = run_moro(r#"
fn main() {
    let x: Option[i32] = Some(7);
    let y: Option[i32] = x;
    match x {
        Some(v) => { print(v); },
        None => { print("none"); },
    }
    match y {
        Some(v) => { print(v); },
        None => { print("none"); },
    }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "7\n7");
}

#[test]
fn push_immutable_rejected() {
    let err = check_moro(r#"
fn main() {
    let a: [i32] = [1];
    push(a, 2);
}
"#).unwrap_err();
    assert!(err.contains("immutable"), "{}", err);
}

#[test]
fn match_expr_option() {
    let out = run_moro(r#"
fn main() {
    let x: Option[i32] = Some(10);
    let y = match x { Some(v) => v + 5, None => 0 };
    print(y);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "15");
}

#[test]
fn match_expr_result() {
    let out = run_moro(r#"
fn main() {
    let x: Result[i32, string] = Err("bad");
    let y = match x { Ok(v) => v, Err(e) => { print(e); 0 } };
    print(y);
}
"#);
    // block arms in match expressions are supported (side-effect + value)
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "bad\n0");
}

#[test]
fn match_expr_result_ok() {
    let out = run_moro(r#"
fn main() {
    let x: Result[i32, string] = Ok(7);
    let y = match x { Ok(v) => v + 1, Err(_) => 0 };
    print(y);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "8");
}

#[test]
fn option_helpers() {
    let out = run_moro(r#"
fn main() {
    let a: Option[i32] = Some(3);
    let b: Option[i32] = None;
    print(is_some(a));
    print(is_none(a));
    print(is_some(b));
    print(is_none(b));
    print(unwrap_or(a, 9));
    print(unwrap_or(b, 9));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "true\nfalse\nfalse\ntrue\n3\n9");
}

#[test]
fn result_helpers() {
    let out = run_moro(r#"
fn main() {
    let ok: Result[i32, string] = Ok(1);
    let err: Result[i32, string] = Err("e");
    print(is_ok(ok));
    print(is_err(ok));
    print(is_ok(err));
    print(is_err(err));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "true\nfalse\nfalse\ntrue");
}

#[test]
fn match_expr_non_exhaustive_rejected() {
    let err = check_moro(r#"
fn main() {
    let x: Option[i32] = Some(1);
    let y = match x { Some(v) => v };
    print(y);
}
"#).unwrap_err();
    assert!(err.to_lowercase().contains("non-exhaustive") || err.contains("exhaustive"), "{}", err);
}

#[test]
fn class_methods() {
    let out = run_moro(r#"
class Counter {
    value: i32,
    fn new(v: i32) -> Counter { return Counter { value: v }; }
    fn inc(mut self) -> Counter { self.value = self.value + 1; return self; }
    fn get(self) -> i32 { return self.value; }
}
fn main() {
    let mut c = Counter.new(10);
    c = c.inc();
    c = c.inc();
    print(c.get());
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "12");
}

#[test]
fn impl_methods() {
    let out = run_moro(r#"
struct Counter { value: i32 }
impl Counter {
    fn new(v: i32) -> Counter { return Counter { value: v }; }
    fn inc(mut self) -> Counter { self.value = self.value + 1; return self; }
    fn get(self) -> i32 { return self.value; }
}
fn main() {
    let mut c = Counter.new(9);
    c = c.inc();
    print(c.get());
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "10");
}

#[test]
fn impl_unknown_target_rejected() {
    let err = check_moro(r#"
impl NoSuchType {
    fn f(self) -> i32 { return 1; }
}
fn main() {}
"#).unwrap_err();
    assert!(err.contains("unknown impl target"), "err: {}", err);
}

#[test]
fn trait_shape_basic() {
    let src = r#"
trait Shape {
    fn area(self) -> i64;
    fn name(self) -> string;
}
struct Sq { s: i64 }
impl Shape for Sq {
    fn area(self) -> i64 { return self.s * self.s; }
    fn name(self) -> string { return "sq"; }
}
fn main() {
    let q = Sq { s: 5 };
    print(q.area());
    print(q.name());
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "25\nsq");
    }
}

#[test]
fn trait_missing_method_rejected() {
    let err = check_moro(r#"
trait Shape { fn area(self) -> i64; fn name(self) -> string; }
struct Sq { s: i64 }
impl Shape for Sq { fn area(self) -> i64 { return 1; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("does not implement trait 'Shape'") && err.contains("missing method 'name'"), "err: {}", err);
}

#[test]
fn trait_signature_mismatch_rejected() {
    let err = check_moro(r#"
trait Shape { fn area(self) -> i64; }
struct Sq { s: i64 }
impl Shape for Sq { fn area(self) -> string { return "x"; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("signature does not match trait 'Shape'"), "err: {}", err);
}

#[test]
fn trait_extra_method_rejected() {
    let err = check_moro(r#"
trait Shape { fn area(self) -> i64; }
struct Sq { s: i64 }
impl Shape for Sq {
    fn area(self) -> i64 { return 1; }
    fn bogus(self) -> i64 { return 2; }
}
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("is not part of trait 'Shape'"), "err: {}", err);
}

#[test]
fn trait_unknown_rejected() {
    let err = check_moro(r#"
struct Sq { s: i64 }
impl Nope for Sq { fn area(self) -> i64 { return 1; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("unknown trait 'Nope'"), "err: {}", err);
}

#[test]
fn trait_self_return() {
    let out = run_moro(r#"
trait Grow { fn inc(self) -> Self; }
struct Ctr { n: i64 }
impl Grow for Ctr { fn inc(self) -> Self { return Ctr { n: self.n + 1 }; } }
fn main() { let c = Ctr { n: 1 }; let d = c.inc(); print(d.n); }
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2");
}

#[test]
fn trait_generic_basic() {
    let src = r#"
trait Box<T> {
    fn get(self) -> T;
}
struct Sq { s: i64 }
impl Box<i64> for Sq {
    fn get(self) -> i64 { return self.s; }
}
fn main() {
    let q = Sq { s: 5 };
    print(q.get());
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "5");
    }
}

#[test]
fn trait_generic_arity_mismatch_rejected() {
    let err = check_moro(r#"
trait Box<T> { fn get(self) -> T; }
struct Sq { s: i64 }
impl Box<i64, string> for Sq { fn get(self) -> i64 { return self.s; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("expects 1 type parameter(s)"), "err: {}", err);
}

#[test]
fn trait_generic_signature_mismatch_rejected() {
    let err = check_moro(r#"
trait Box<T> { fn get(self) -> T; }
struct Sq { s: i64 }
impl Box<i64> for Sq { fn get(self) -> string { return "x"; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("signature does not match trait 'Box'"), "err: {}", err);
}

#[test]
fn trait_generic_composite_arg() {
    let src = r#"
trait Box<T> { fn get(self) -> T; fn put(self, x: T) -> T; }
struct Sq { s: i64 }
impl Box<Option[i64]> for Sq {
    fn get(self) -> Option[i64] { return Some(self.s); }
    fn put(self, x: Option[i64]) -> Option[i64] { return x; }
}
fn main() {
    let q = Sq { s: 5 };
    print(q.get());
    print(q.put(Some(9)));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "Some(5)\nSome(9)");
    }
}

#[test]
fn trait_generic_arity_empty_trait_rejected() {
    let err = check_moro(r#"
trait Empty { }
struct Sq { s: i64 }
impl Empty<i64> for Sq { }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("expects 0 type parameter(s)"), "err: {}", err);
}

#[test]
fn import_module() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("math.moro"), r#"
pub fn add(a: i32, b: i32) -> i32 { return a + b; }
pub struct Point { x: i32, y: i32 }
pub fn make(x: i32, y: i32) -> Point { return Point { x: x, y: y }; }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "math.moro" as math;
fn main() {
    let p = math.make(2, 3);
    print(math.add(p.x, p.y));
}
"#).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("run").arg(&main).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "5");
}

#[test]
fn import_nested_subdir() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("inner.moro"), r#"
pub fn val() -> i64 { return 7; }
pub fn get() -> i64 { return val() + 1; }
"#).unwrap();
    std::fs::write(sub.join("mid.moro"), r#"
import "inner.moro" as inner;
pub fn via() -> i64 { return inner.get(); }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "sub/mid.moro" as m;
fn main() { print(m.via()); }
"#).unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "8");
    }
}

#[test]
fn import_alias_collision() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("xlib.moro"), "pub fn f() -> i64 { return 1; }\n").unwrap();
    std::fs::write(dir.join("ylib.moro"), "pub fn f() -> i64 { return 2; }\n").unwrap();
    std::fs::write(dir.join("a.moro"), "import \"xlib.moro\" as lib;\npub fn fa() -> i64 { return lib.f() * 10; }\n").unwrap();
    std::fs::write(dir.join("b.moro"), "import \"ylib.moro\" as lib;\npub fn fb() -> i64 { return lib.f() * 100; }\n").unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, "import \"a.moro\" as a;\nimport \"b.moro\" as b;\nfn main() { print(a.fa()); print(b.fb()); }\n").unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "10\n200", "stdout: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn import_transitive_struct() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inner.moro"), r#"
pub struct Wrap { v: i64 }
impl Wrap {
    pub fn dv(self) -> i64 { return self.v * 2; }
}
pub fn make(v: i64) -> Wrap { return Wrap { v: v }; }
"#).unwrap();
    std::fs::write(dir.join("mid.moro"), r#"
import "inner.moro" as inner;
pub fn make_wrap(v: i64) -> inner.Wrap { return inner.make(v); }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "mid.moro" as m;
fn main() { let w = m.make_wrap(21); print(w.v); print(w.dv()); }
"#).unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "21\n42", "stdout: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn import_transitive_enum() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inner.moro"), r#"
pub enum E { A(i64), B }
pub fn make(v: i64) -> E { return E::A(v); }
"#).unwrap();
    std::fs::write(dir.join("mid.moro"), r#"
import "inner.moro" as inner;
pub fn make_e(v: i64) -> inner.E { return inner.make(v); }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "mid.moro" as m;
fn main() {
    let e = m.make_e(7);
    match e {
        inner.E::A(v) => { print(v); }
        inner.E::B => { print(0); }
    }
}
"#).unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7", "stdout: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn import_enum_method_all_modes() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shape.moro"), r#"
pub enum Shape { Circle(i64), Rect(i64, i64) }
impl Shape { pub fn area(self) -> i64 { return match self { Shape::Circle(r) => r * r * 3, Shape::Rect(w, h) => w * h }; } }
pub fn make() -> Shape { return Shape::Rect(3, 4); }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "shape.moro" as sp;
fn main() { let s = sp.make(); print(s.area()); let c = sp.Shape::Circle(2); print(c.area()); }
"#).unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&main).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
    outs.push(Command::new(&exe).output().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "12\n12", "stdout: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn import_stem_collision() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(dir.join("d1")).unwrap();
    std::fs::create_dir_all(dir.join("d2")).unwrap();
    std::fs::write(dir.join("d1/lib.moro"), "pub fn f() -> i64 { return 1; }\n").unwrap();
    std::fs::write(dir.join("d2/lib.moro"), "pub fn f() -> i64 { return 2; }\n").unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "d1/lib.moro" as l1;
import "d2/lib.moro" as l2;
fn main() { print(l1.f()); print(l2.f()); }
"#).unwrap();
    let mut outs = Vec::new();
    for mode in ["run", "bcrun"] {
        outs.push(std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg(mode).arg(&main).output().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    for out in &outs {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "1\n2", "stdout: {}", String::from_utf8_lossy(&out.stdout));
    }
}

#[test]
fn import_private_method_rejected() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("m.moro"), r#"
pub struct S { x: i32 }
impl S {
    fn secret(self) -> i32 { return self.x; }
    pub fn ok(self) -> i32 { return self.x; }
}
pub fn make(x: i32) -> S { return S { x: x }; }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "m.moro" as m;
fn main() {
    let s = m.make(7);
    print(s.secret());
}
"#).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("check").arg(&main).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "should reject private method");
    let err = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(err.to_lowercase().contains("secret") || err.to_lowercase().contains("method") || err.to_lowercase().contains("unknown"), "stderr: {}", err);
}

#[test]
fn bcrun_pop() {
    let out = run_moro_bcrun(r#"
fn main() {
    let mut a: [i32] = [1, 2, 3];
    let x = pop(a);
    print(x);
    print(len(a));
    print(pop(a));
    print(pop(a));
    print(pop(a));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "Some(3)\n2\nSome(2)\nSome(1)\nNone");
}

#[test]
fn bcrun_struct_class_impl() {
    let out = run_moro_bcrun(r#"
struct Point { x: i32, y: i32 }
class Counter {
    v: i32,
    fn new(start: i32) -> Counter { return Counter { v: start }; }
    fn inc(mut self) -> Counter { self.v = self.v + 1; return self; }
    fn get(self) -> i32 { return self.v; }
}
impl Point { fn sum(self) -> i32 { return self.x + self.y; } }
fn main() {
    let mut p = Point { x: 2, y: 3 };
    print(p.x);
    p.y = 10;
    print(p.sum());
    let mut c = Counter { v: 0 };
    c = c.inc();
    c = c.inc();
    print(c.get());
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "2\n12\n2");
}

#[test]
fn bcrun_option_result_match() {
    let out = run_moro_bcrun(r#"
fn main() {
    let a: Option[i32] = Some(5);
    let x = match a { Some(v) => v + 1, None => 0 };
    let r: Result[i32, string] = Ok(9);
    let n: Option[i32] = None;
    print(x);
    print(is_ok(r));
    print(unwrap_or(n, 7));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "6\ntrue\n7");
}

#[test]
fn bcrun_import_module() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("math.moro"), r#"
pub fn add(a: i32, b: i32) -> i32 { return a + b; }
pub struct Point { x: i32, y: i32 }
impl Point { pub fn sum(self) -> i32 { return self.x + self.y; } }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "math.moro" as math;
fn main() {
    let p = math.Point { x: 2, y: 3 };
    print(math.add(1, 4));
    print(p.sum());
}
"#).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcrun").arg(&main).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\n5");
}

#[test]
fn bcbuild_and_bcrun_morobc() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.moro");
    let bc = dir.join("main.morobc");
    std::fs::write(&main, r#"
fn main() {
    let mut a: [i32] = [1, 2];
    push(a, 3);
    print(len(a));
    print(pop(a));
}
"#).unwrap();
    let build = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcbuild").arg(&main).arg("-o").arg(&bc).output().unwrap();
    assert!(build.status.success(), "build stderr: {}", String::from_utf8_lossy(&build.stderr));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcrun").arg(&bc).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "run stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "3\nSome(3)");
}

#[test]
fn unwrap_expect_option_result() {
    let out = run_moro(r#"
fn main() {
    let a: Option[i32] = Some(5);
    let b: Result[i32, string] = Ok(9);
    print(unwrap(a));
    print(unwrap(b));
    let c: Option[i32] = Some(7);
    print(expect(c, "nope"));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\n9\n7");
}

#[test]
fn unwrap_none_panics() {
    let out = run_moro(r#"
fn main() {
    let a: Option[i32] = None;
    print(unwrap(a));
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unwrap() called on None"), "{}", stderr);
}

#[test]
fn expect_none_panics() {
    let out = run_moro(r#"
fn main() {
    let a: Option[i32] = None;
    print(expect(a, "boom"));
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("expect(): boom"), "{}", stderr);
}

#[test]
fn string_interpolation_basic() {
    let out = run_moro(r#"
fn main() {
    let name = "Moro";
    let n = 3;
    print(f"hi {name} {n}");
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "hi Moro 3");
}

#[test]
fn file_io_basic() {
    let dir = std::env::temp_dir().join(format!("moro_io_basic_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.txt").to_string_lossy().replace('\\', "/");
    let src = format!(r#"
fn main() {{
    let p = "{path}";
    print(file_exists(clone(p)));
    let w = write_file(clone(p), "hello");
    print(is_ok(w));
    print(file_exists(clone(p)));
    let r = read_file(clone(p));
    print(unwrap(r));
}}
"#, path = path);
    let out = run_moro(&src);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "false\ntrue\ntrue\nhello");
}

#[test]
fn for_loop_basic() {
    let out = run_moro(r#"
fn main() {
    let mut sum = 0;
    let arr = [1, 2, 3, 4, 5];
    for x in arr {
        if x == 3 { continue; }
        if x == 5 { break; }
        sum = sum + x;
    }
    print(sum);
    print(len(arr));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "7\n5");
}


#[test]
fn mod_and_bool_ops() {
    let out = run_moro(r#"
fn main() {
    print(10 % 3);
    print(7 % 2);
    print(true && false);
    print(true || false);
    print(false && (1 / 0 == 0));
    print(true || (1 / 0 == 0));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1\n1\nfalse\ntrue\nfalse\ntrue");
}

#[test]
fn comments_work() {
    let out = run_moro(r#"
fn main() {
    // line comment
    let x = 1; /* block comment */ let y = 2;
    /* multi
       line
       comment */
    let z = x + y; // inline
    print(z);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
}

#[test]
fn to_string_builtin() {
    let out = run_moro(r#"
fn main() {
    let a: i32 = 42;
    let b: i64 = 7;
    let c = true;
    let s = "hi";
    print(to_string(a));
    print(to_string(b));
    print(to_string(c));
    print(to_string(s));
    print(s);
    print(f"v={to_string(a)}");
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "42\n7\ntrue\nhi\nhi\nv=42");
}

#[test]
fn ok_or_builtin() {
    let out = run_moro(r#"
fn main() {
    let a: Option[i32] = Some(5);
    let b: Option[i32] = None;
    let r1: Result[i32, string] = ok_or(a, "missing");
    let r2: Result[i32, string] = ok_or(b, "missing");
    print(match r1 { Ok(v) => v, Err(_) => 0 });
    print(match r2 { Ok(_) => "ok", Err(e) => e });
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\nmissing");
}

#[test]
fn index_assign_field_target() {
    let out = run_moro(r#"
struct Bag { items: [i32] }
class Boxed {
    items: [i32]
    fn set(mut self, i: i32, v: i32) -> Boxed {
        self.items[i] = v;
        return self;
    }
    fn get(self, i: i32) -> i32 {
        return self.items[i];
    }
}
fn main() {
    let mut b = Bag { items: [1, 2, 3] };
    b.items[1] = 9;
    print(b.items[1]);
    let mut c = Boxed { items: [10, 20, 30] };
    c = c.set(2, 99);
    print(c.items[2]);
    print(c.items[0]);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "9\n99\n10");
}

#[test]
fn push_pop_field_target() {
    let out = run_moro(r#"
struct Bag { items: [i32] }
class Boxed {
    items: [i32]
    fn add(mut self, v: i32) -> Boxed {
        push(self.items, v);
        return self;
    }
    fn take(mut self) -> Boxed {
        let _ = pop(self.items);
        return self;
    }
}
fn main() {
    let mut b = Bag { items: [1] };
    push(b.items, 2);
    push(b.items, 3);
    print(len(b.items));
    let p = pop(b.items);
    match p { Some(v) => { print(v); } None => { print(-1); } }
    print(len(b.items));

    let mut c = Boxed { items: [10] };
    c = c.add(20);
    c = c.add(30);
    print(len(c.items));
    c = c.take();
    print(len(c.items));
    print(c.items[0]);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "3\n3\n2\n3\n2\n10");
}

#[test]
fn push_pop_nested_field_target() {
    let out = run_moro(r#"
struct Inner { items: [i32] }
struct Outer { inner: Inner }
class Boxed {
    inner: Inner
    fn add(mut self, v: i32) -> Boxed {
        push(self.inner.items, v);
        return self;
    }
    fn take(mut self) -> i32 {
        let v = pop(self.inner.items);
        return match v { Some(x) => x, None => 0 };
    }
}
fn main() {
    let mut o = Outer { inner: Inner { items: [1] } };
    push(o.inner.items, 2);
    push(o.inner.items, 3);
    print(len(o.inner.items));
    let p = pop(o.inner.items);
    match p { Some(v) => { print(v); } None => { print(-1); } }
    print(o.inner.items[0]);

    let mut b = Boxed { inner: Inner { items: [0] } };
    b = b.add(10);
    b = b.add(20);
    let t = b.take();
    print(t);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "3\n3\n1\n20");
}

#[test]
fn nested_field_assign() {
    let out = run_moro(r#"
struct Inner { x: i32, items: [i32] }
struct Outer { inner: Inner }
class Boxed {
    inner: Inner,
    fn set(mut self, v: i32) -> Boxed {
        self.inner.x = v;
        self.inner.items[0] = v;
        return self;
    }
}
fn main() {
    let mut o = Outer { inner: Inner { x: 1, items: [10, 20] } };
    o.inner.x = 5;
    o.inner.items[1] = 99;
    print(o.inner.x);
    print(o.inner.items[0]);
    print(o.inner.items[1]);
    let mut b = Boxed { inner: Inner { x: 0, items: [0, 0] } };
    b = b.set(7);
    print(b.inner.x);
    print(b.inner.items[0]);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\n10\n99\n7\n7");
}

#[test]
fn complex_lvalue_targets() {
    let out = run_moro(r#"
struct Inner { x: i32 }
struct Mid { arr: [Inner] }
struct Outer { mid: Mid }
fn main() {
    let mut arr: [Inner] = [Inner { x: 1 }, Inner { x: 2 }];
    arr[0].x = 10;
    arr[1].x = 20;
    print(arr[0].x);
    print(arr[1].x);

    let mut o = Outer { mid: Mid { arr: [Inner { x: 3 }] } };
    o.mid.arr[0].x = 30;
    print(o.mid.arr[0].x);

    let mut m: [[i32]] = [[1, 2], [3, 4]];
    push(m[0], 9);
    let p = pop(m[1]);
    m[0][0] = 7;
    print(m[0][0]);
    print(m[0][2]);
    match p { Some(v) => { print(v); } None => { print(0); } }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "10\n20\n30\n7\n9\n4");
}
#[test]
fn cli_args_env_exit_basic() {
    let out = run_moro(r#"
fn main() {
    let a = args();
    print(len(a));
    let g = env_get("MORO_TEST_DOES_NOT_EXIST_XYZ");
    match g { Some(_) => { print("bad"); } None => { print("none"); } }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "0\nnone");
}

#[test]
fn string_builtins_basic() {
    let out = run_moro(r#"
fn main() {
    let s = "  hello world  ";
    print(trim(s));
    print(contains("hello world", "world"));
    print(contains("hello world", "nope"));
    print(starts_with("hello", "he"));
    print(starts_with("hello", "lo"));
    print(ends_with("hello", "lo"));
    print(ends_with("hello", "he"));
    print(replace("a-b-c", "-", ":"));
    let parts = split("a,b,c", ",");
    print(len(parts));
    print(parts[0]);
    print(parts[2]);
    print(join(parts, "-"));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "hello world\ntrue\nfalse\ntrue\nfalse\ntrue\nfalse\na:b:c\n3\na\nc\na-b-c");
}


#[test]
fn string_more_builtins_basic() {
    let out = run_moro(r#"
fn main() {
    let s = "hello";
    let c = char_at(s, 1);
    let bad = char_at(s, 99);
    match c { Some(v) => { print(v); } None => { print("none"); } }
    match bad { Some(v) => { print(v); } None => { print("none"); } }
    print(substring("hello", 1, 3));
    print(index_of("hello", "ll"));
    print(index_of("hello", "zz"));
    let n = parse_int("42");
    let e = parse_int("x");
    match n { Ok(v) => { print(v); } Err(_) => { print("err"); } }
    match e { Ok(v) => { print(v); } Err(msg) => { print(msg); } }
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "e\nnone\nell\n2\n-1\n42\ninvalid integer");
}

#[test]
fn compound_assignment_basic() {
    let out = run_moro(r#"
struct P { v: i32 }
fn main() {
    let mut x: i32 = 10;
    x += 5;
    x -= 2;
    x *= 3;
    x /= 2;
    x %= 5;
    print(x);

    let mut p = P { v: 1 };
    p.v += 9;
    p.v -= 2;
    print(p.v);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "4\n8");
}

#[test]
fn for_range_basic() {
    let out = run_moro(r#"
fn main() {
    let mut sum: i32 = 0;
    for i in 0..5 {
        sum += i;
    }
    print(sum);

    let mut n: i64 = 0;
    for i in 2..6 {
        n += i;
    }
    print(n);

    let mut c: i32 = 0;
    for i in 0..10 {
        if i == 3 { continue; }
        if i == 7 { break; }
        c += 1;
    }
    print(c);
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "10\n14\n6");
}

#[test]
fn assert_builtin_basic() {
    let out = run_moro(r#"
fn main() {
    assert(true);
    assert(1 + 1 == 2, "math broke");
    print("ok");
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");

    let out = run_moro(r#"
fn main() {
    assert(false, "boom");
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("boom"), "{}", stderr);
}

#[test]
fn panic_builtin_basic() {
    let out = run_moro(r#"
fn main() {
    panic("boom");
}
"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("boom"), "{}", stderr);
}

#[test]
fn for_range_inclusive_and_abs_min_max() {
    let out = run_moro(r#"
fn main() {
    let mut s: i32 = 0;
    for i in 1..=5 { s += i; }
    print(s);

    let mut c: i32 = 0;
    for i in 0..=3 { c += 1; }
    print(c);

    print(abs(-7));
    print(abs(7));
    print(min(3, 9));
    print(max(3, 9));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "15\n4\n7\n7\n3\n9");
}

#[test]
fn beta3_class_struct_objects() {
    let src = r#"
class Item {
    name: string,
    count: i32,
    fn new(n: string, c: i32) -> Item { return Item { name: n, count: c }; }
    fn add_one(mut self) -> Item { self.count = self.count + 1; return self; }
    fn label(self) -> string { return f"Item {self.name} x{self.count}"; }
    fn get_name(self) -> string { return self.name; }
}
struct Point { x: i32, y: i32 }
fn main() {
    let mut it = Item.new("box", 2);
    print(it.label());
    print(it.get_name());
    it = it.add_one();
    print(it.label());
    print(it.name);
    print(it.count);
    let mut p = Point { x: 1, y: 2 };
    p.x = 9;
    print(p.x + p.y);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "Item box x2\nbox\nItem box x3\nbox\n3\n11");
    }
}

#[test]
fn beta3_arrays_for_strings() {
    let src = r#"
fn main() {
    let mut items: [i32] = [10, 20, 30];
    print(items[0] + items[2]);
    print(len(items));
    push(items, 40);
    print(len(items));
    let v = pop(items);
    match v { Some(x) => { print(x); } None => { print(-1); } }
    for item in items { print(item); }
    let words: [string] = ["a", "b"];
    print(words[1]);
    print(len(words));
    let name = "Moro";
    print(f"Hello {name}");
    let parts = split("a,b,c", ",");
    print(len(parts));
    print(parts[1]);
    print(trim("  hi  "));
    let n = parse_int("42");
    match n { Ok(v) => { print(v + 1); } Err(e) => { print(e); } }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "40\n3\n4\n40\n10\n20\n30\nb\n2\nHello Moro\n3\nb\nhi\n43");
    }
}

#[test]
fn beta3_error_messages_helpful() {
    // unknown field lists available fields
    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
fn main() { let p = Point { x: 1, y: 2 }; print(p.zzz); }
"#).unwrap_err();
    assert!(err.contains("Point") && err.contains("x") && err.contains("y"), "{}", err);

    // unknown method lists available methods
    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
impl Point { fn sum(self) -> i32 { return self.x + self.y; } }
fn main() { let p = Point { x: 1, y: 2 }; print(p.nope()); }
"#).unwrap_err();
    assert!(err.contains("sum"), "{}", err);

    // moved value hint
    let err = check_moro(r#"
fn take(s: string) -> string { return s; }
fn main() { let s = "hi"; let t = take(s); print(s); }
"#).unwrap_err();
    assert!(err.contains("moved") && err.contains("clone()"), "{}", err);
}

#[test]
fn unknown_type_name_rejected() {
    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
struct S { f: Undefined }
fn main() { let s = S { f: 1 }; print(s.x); }
"#).unwrap_err();
    assert!(err.contains("unknown struct 'Undefined'"), "{}", err);
    assert!(err.contains("Point") && err.contains("S"), "{}", err);

    let err = check_moro(r#"
struct Point { x: i32, y: i32 }
fn main() { let x: Undefined = 1; print(x); }
"#).unwrap_err();
    assert!(err.contains("unknown struct 'Undefined'"), "{}", err);

    let err = check_moro(r#"
fn f(x: Nope) -> i32 { return 1; }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("unknown struct 'Nope'"), "{}", err);
    assert!(err.contains("no accessible types declared"), "{}", err);
}

#[test]
fn duplicate_function_and_method_rejected() {
    let err = check_moro(r#"
fn f() -> i32 { return 1; }
fn f() -> i32 { return 2; }
fn main() { print(f()); }
"#).unwrap_err();
    assert!(err.contains("duplicate function 'f'"), "{}", err);

    let err = check_moro(r#"
struct S { x: i32 }
impl S { fn m(self) -> i32 { return 1; } }
impl S { fn m(self) -> i32 { return 2; } }
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("duplicate method") && err.contains("m"), "{}", err);
}

#[test]
fn builtin_shadowing_user_fn() {
    let src = r#"
fn len(x: i32) -> i32 { return x + 1; }
fn main() { print(len(5)); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "6");
    }
}

#[test]
fn negative_index_wraps() {
    let src = r#"
fn main() {
    let a: [i32] = [10, 20, 30];
    print(a[-1]);
    print(a[-3]);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "30\n10");
    }
}

#[test]
fn parser_errors_are_readable() {
    let out = run_moro("fn main() { let x = 1 print(x); }\n");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("expected ';'"), "{}", err);
    assert!(err.contains("identifier 'print'"), "{}", err);
    assert!(!err.contains("got Ident") && !err.contains("got Eq"), "{}", err);
}

#[test]
fn static_self_call_rejected() {
    let err = check_moro(r#"
struct S { x: i32 }
impl S { fn get(self) -> i32 { return self.x; } fn make() -> S { return S { x: 1 }; } }
fn main() { print(S.get()); }
"#).unwrap_err();
    assert!(err.contains("requires self"), "{}", err);
    // no-self static calls still work
    let out = run_moro(r#"
struct S { x: i32 }
impl S { fn make() -> S { return S { x: 7 }; } }
fn main() { let s = S.make(); print(s.x); }
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}

#[test]
fn push_pop_immutable_message() {
    let err = check_moro(r#"
fn main() { let a: [i32] = [1]; push(a, 2); }
"#).unwrap_err();
    assert!(err.contains("mutable") && err.contains("'a'"), "{}", err);
    let err = check_moro(r#"
fn main() { let a: [i32] = [1]; let v = pop(a); }
"#).unwrap_err();
    assert!(err.contains("mutable") && err.contains("'a'"), "{}", err);
}

#[test]
fn builtin_arity_message_has_got_count() {
    let err = check_moro(r#"
fn main() { print(abs(1, 2)); }
"#).unwrap_err();
    assert!(err.contains("abs() expects 1 arg, got 2"), "{}", err);
    let err = check_moro(r#"
fn main() { let s = "x"; print(contains(s)); }
"#).unwrap_err();
    assert!(err.contains("got 1"), "{}", err);
}

#[test]
fn clamp_sign_pow_basic() {
    let out = run_moro(r#"
fn main() {
    print(clamp(5, 1, 10));
    print(clamp(-5, 1, 10));
    print(clamp(50, 1, 10));
    print(sign(-9));
    print(sign(0));
    print(sign(9));
    print(pow(2, 10));
    print(pow(3, 3));
}
"#);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "5\n1\n10\n-1\n0\n1\n1024\n27");
}

#[test]
fn beta6_floats_and_print() {
    let src = r#"
fn main() {
    print(3.14);
    print(1.0 / 3.0);
    print(0.1 + 0.2);
    print(2.5 * 4.0);
    print(1 + 2.5);
    let x: f64 = 3;
    print(x);
    print(1.5 < 2.5);
    print(abs(-2.5));
    print(min(1.5, 2.5));
    print(clamp(5.0, 1.0, 3.0));
    print(sign(-2.5));
    print(to_string(2.5));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "3.14\n0.3333333333333333\n0.30000000000000004\n10\n3.5\n3\ntrue\n2.5\n1.5\n3\n-1\n2.5");
    }
}

#[test]
fn beta6_leading_dot_float() {
    let src = r#"
fn main() {
    let x: f64 = .5;
    print(x + .25);
    print(1.5 + .5);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "0.75\n2");
    }
}

#[test]
fn beta6_f64_binding_coerce() {
    let src = r#"
fn main() {
    let x: f64 = 5;
    print(x / 2);
    let big: f64 = 9223372036854775807;
    print(big);
    print(big * 2);
    let arr: [f64] = [1, 2];
    print(arr[0] / 2);
    let r: Result[i64, f64] = Err(9223372036854775807);
    match r { Ok(v) => { print(v); }, Err(e) => { print(e * 2); } }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "2.5\n9223372036854776000\n18446744073709552000\n0.5\n18446744073709552000");
    }
}

#[test]
fn beta6_nested_block_comment() {
    let src = r#"
fn main() {
    let x: i64 = 1 /* outer /* inner */ still comment */ + 2;
    print(x);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
    }
}

#[test]
fn beta6_i64_min_literal() {
    let src = r#"
fn main() {
    let x: i64 = -9223372036854775808;
    print(x);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "-9223372036854775808");
    }
}

#[test]
fn beta6_implicit_tail_return() {
    let src = r#"
fn five() -> i64 { 5 }
fn pick(x: i64) -> i64 { match x { 1 => 10, _ => 20 } }
fn maybe(c: bool) -> i64 { if c { return 1; } 5 }
fn nothing() { 5 }
fn main() {
    print(five());
    print(pick(1));
    print(pick(9));
    print(maybe(true));
    print(maybe(false));
    let f = fn(x: i64) -> i64 { x + 1 };
    print(f(2));
    print(nothing());
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "5\n10\n20\n1\n5\n3\n()");
    }
}

#[test]
fn beta6_tail_unreachable_after_return() {
    let src = r#"
fn f(x: i64) -> i64 { return x; print(999); }
fn main() { print(f(1)); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    }
}

#[test]
fn beta6_match_arm_block_return() {
    let src = r#"
fn classify(n: i64) -> string {
    return match n {
        1 => { return "one"; }
        _ => { print("side"); return "other"; }
    }
}
fn main() {
    print(classify(1));
    print(classify(9));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "one\nside\nother");
    }
    let err = run_moro("fn f() -> string { return match 1 { _ => { return 42; } } }\nfn main() { print(f()); }\n");
    assert!(!err.status.success());
    let stderr = String::from_utf8_lossy(&err.stderr);
    assert!(stderr.contains("return type mismatch: expected string, got i64"), "stderr: {}", stderr);
}

#[test]
fn beta6_block_statement() {
    let src = r#"
fn seven() -> i64 { { return 7; } }
fn main() {
    let x: i64 = 10;
    { let x: i64 = x + 1; print(x); }
    print(x);
    print(seven());
    let mut i: i64 = 0;
    while i < 5 { { if i == 2 { break; } print(i); } i = i + 1; }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "11\n10\n7\n0\n1");
    }
    let err = run_moro("fn main() { { let y: i64 = 5; } print(y); }\n");
    assert!(!err.status.success());
    let stderr = String::from_utf8_lossy(&err.stderr);
    assert!(stderr.contains("undefined variable 'y'"), "stderr: {}", stderr);
}

#[test]
fn beta6_bool_match_exhaustive() {
    let src = r#"
fn main() {
    let b: bool = true;
    let y = match b { true => 1, false => 2 };
    print(y);
    match b { true => { print(10); } false => { print(20); } }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1\n10");
    }
    let err = run_moro("fn main() { let y = match true { true => 1 }; print(y); }\n");
    assert!(!err.status.success());
    assert!(String::from_utf8_lossy(&err.stderr).contains("non-exhaustive match on bool"), "stderr: {}", String::from_utf8_lossy(&err.stderr));
}

#[test]
fn beta6_none_in_compare_and_array() {
    let src = r#"
fn main() {
    let x: Option[i64] = None;
    print(x);
    print(x == None);
    print(None != Some(1));
    let mut a: [Option[i64]] = [Some(3), None, Some(1)];
    print(a);
    print(a[1] == None);
    let v = if true { Some(9) } else { None };
    print(v);
    let w: Option[Option[i64]] = Some(None);
    print(w == Some(None));
    print(w == None);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "None\ntrue\ntrue\n[Some(3), None, Some(1)]\ntrue\nSome(9)\ntrue\nfalse");
    }
}

#[test]
fn beta6_try_operator() {
    let src = r#"
fn div(a: i64, b: i64) -> Result[i64, string] {
    if b == 0 { return Err("div0"); }
    return Ok(a / b);
}
fn calc() -> Result[i64, string] {
    let q = div(10, 2)?;
    let r = div(1, 0)?;
    return Ok(q + r);
}
fn get_first() -> Option[i64] {
    let mut xs: [i64] = [42];
    let v = pop(xs)?;
    return Some(v);
}
fn none_path() -> Option[i64] {
    let mut xs: [i64] = [];
    let v = pop(xs)?;
    return Some(v);
}
fn main() {
    match calc() { Ok(v) => { print(v); } Err(e) => { print(e); } }
    match get_first() { Some(v) => { print(v); } None => { print(-1); } }
    match none_path() { Some(v) => { print(v); } None => { print(-1); } }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "div0\n42\n-1");
    }
}

#[test]
fn beta6_try_wrong_fn_err() {
    let err = check_moro(r#"
fn f() -> i32 {
    let n = parse_int("42")?;
    return n;
}
fn main() { print(1); }
"#).unwrap_err();
    assert!(err.contains("requires the enclosing function to return"), "{}", err);
}

#[test]
fn beta6_shorthand_struct() {
    let src = r#"
struct Point { x: i32, y: i32 }
fn main() {
    let x = 3;
    let y = 4;
    let p = Point { x, y };
    print(p.x + p.y);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "7");
    }
}

#[test]
fn beta6_string_index() {
    let src = r#"
fn main() {
    let s = "héllo";
    print(s[1]);
    print(s[-1]);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "é\no");
    }
}

#[test]
fn beta6_string_index_oob() {
    let out = run_moro(r#"
fn main() {
    let s = "hi";
    print(s[5]);
}
"#);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("index out of bounds"), "{}", err);
}

#[test]
fn beta6_string_index_assign_err() {
    let err = check_moro(r#"
fn main() {
    let mut s = "hi";
    s[0] = "x";
}
"#).unwrap_err();
    assert!(err.contains("strings are immutable"), "{}", err);
}

#[test]
fn beta6_dot_methods() {
    let src = r#"
fn main() {
    let s = "  hi  ";
    print(s.trim());
    print(s.len());
    let parts = "a,b,c".split(",");
    print(parts[1]);
    print("hello".contains("ell"));
    let mut a: [i32] = [1, 2];
    a.push(3);
    print(a.len());
    print(a.pop());
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "hi\n6\nb\ntrue\n3\nSome(3)");
    }
}

#[test]
fn beta6_if_expr() {
    let src = r#"
fn main() {
    let x = if 3 > 2 { 10 } else { 20 };
    print(x);
    let y = if x < 5 { "small" } else if x < 15 { "mid" } else { "big" };
    print(y);
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n","\n"), "10\nmid");
    }
}

#[test]
fn beta6_if_expr_mismatch_err() {
    let err = check_moro(r#"
fn main() {
    let x = if true { 1 } else { "s" };
    print(x);
}
"#).unwrap_err();
    assert!(err.contains("if branches have different types"), "{}", err);
}

#[test]
fn beta6_if_expr_missing_else() {
    let out = run_moro(r#"
fn main() {
    let x = if true { 1 };
    print(x);
}
"#);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("if expression requires an 'else' branch"), "{}", err);
}


#[test]
fn beta7_big_int_literals() {
    let src = r##"
fn main() {
    print(9223372036854775807);
    print(5000000000);
    print(9223372036854775807 + 1);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "9223372036854775807\n5000000000\n-9223372036854775808");
    }
}

#[test]
fn beta7_int_overflow_literal_error() {
    let out = run_moro(r##"
fn main() { print(99999999999999999999999); }
"##);
    assert!(!out.status.success(), "stdout: {}", String::from_utf8_lossy(&out.stdout));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("integer literal out of range"), "stderr: {}", err);
}

#[test]
fn beta7_abs_min_no_panic() {
    let src = r##"
fn main() {
    let m = -9223372036854775807 - 1;
    print(abs(m));
    print(-m);
    print(abs(-5));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "-9223372036854775808\n-9223372036854775808\n5");
    }
}

#[test]
fn beta7_split_empty_sep() {
    let src = r##"
fn main() {
    let c = split("abc", "");
    print(len(c));
    print(len(c[0]));
    print(c[1]);
    print(len(c[4]));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "5\n0\na\n0");
    }
}

#[test]
fn beta7_trailing_commas() {
    let src = r##"
fn f(x: i32) -> i32 { return x; }
fn main() {
    let a = [1, 2,];
    print(len(a));
    print(f(41,));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "2\n41");
    }
}

#[test]
fn beta7_bare_return_ok() {
    let src = r##"
fn f() { return }
fn main() {
    f();
    print(1);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1");
    }
}

#[test]
fn beta7_float_inf() {
    let src = r##"
fn main() {
    print(1e999);
    print(-1e999);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "inf\n-inf");
    }
}


#[test]
fn deep_recursion_20000() {
    let src = r##"
fn sum(n: i64) -> i64 { if n <= 0 { return 0; } return n + sum(n - 1); }
fn main() { print(sum(20000)); }
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "200010000");
    }
}


#[test]
fn bccache_hit_and_main_change() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.moro");
    let run_bcrun = |dir: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg("bcrun").arg(dir.join("main.moro")).output().unwrap()
    };
    std::fs::write(&main, "fn main() { print(1); }\n").unwrap();
    for _ in 0..2 {
        let out = run_bcrun(&dir);
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    }
    std::fs::write(&main, "fn main() { print(2); }\n").unwrap();
    let out = run_bcrun(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bccache_module_invalidation() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let math = dir.join("math.moro");
    let main = dir.join("main.moro");
    std::fs::write(&main, "import \"math.moro\" as math;\nfn main() { print(math.v()); }\n").unwrap();
    let run_bcrun = |dir: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg("bcrun").arg(dir.join("main.moro")).output().unwrap()
    };
    std::fs::write(&math, "pub fn v() -> i32 { return 1; }\n").unwrap();
    let out = run_bcrun(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    let out = run_bcrun(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    std::fs::write(&math, "pub fn v() -> i32 { return 2; }\n").unwrap();
    let out = run_bcrun(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bccache_disabled_env_still_works() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, "fn main() { print(7); }\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcrun").arg(&main).env("MORO_NO_CACHE", "1").output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}


#[test]
fn cache_bcrun_reuse_and_main_invalidate() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.moro");
    let run = |p: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_moro")).arg("bcrun").arg(p).output().unwrap()
    };
    std::fs::write(&main, "fn main() { print(1); }\n").unwrap();
    let out1 = run(&main);
    assert!(out1.status.success(), "stderr: {}", String::from_utf8_lossy(&out1.stderr));
    assert_eq!(String::from_utf8_lossy(&out1.stdout).trim(), "1");
    let out2 = run(&main);
    assert!(out2.status.success(), "stderr: {}", String::from_utf8_lossy(&out2.stderr));
    assert_eq!(String::from_utf8_lossy(&out2.stdout).trim(), "1");
    std::fs::write(&main, "fn main() { print(2); }\n").unwrap();
    let out3 = run(&main);
    assert!(out3.status.success(), "stderr: {}", String::from_utf8_lossy(&out3.stderr));
    assert_eq!(String::from_utf8_lossy(&out3.stdout).trim(), "2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cache_module_change_invalidates() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let helper = dir.join("math.moro");
    let main = dir.join("main.moro");
    let run = |p: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_moro")).arg("bcrun").arg(p).output().unwrap()
    };
    std::fs::write(&helper, "pub fn val() -> i32 { return 1; }\n").unwrap();
    std::fs::write(&main, "import \"math.moro\" as math;\nfn main() { print(math.val()); }\n").unwrap();
    let out1 = run(&main);
    assert!(out1.status.success(), "stderr: {}", String::from_utf8_lossy(&out1.stderr));
    assert_eq!(String::from_utf8_lossy(&out1.stdout).trim(), "1");
    let out2 = run(&main);
    assert!(out2.status.success(), "stderr: {}", String::from_utf8_lossy(&out2.stderr));
    assert_eq!(String::from_utf8_lossy(&out2.stdout).trim(), "1");
    std::fs::write(&helper, "pub fn val() -> i32 { return 2; }\n").unwrap();
    let out3 = run(&main);
    assert!(out3.status.success(), "stderr: {}", String::from_utf8_lossy(&out3.stderr));
    assert_eq!(String::from_utf8_lossy(&out3.stdout).trim(), "2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cache_disabled_env_still_works() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("test.moro");
    std::fs::write(&f, "fn main() { print(7); }\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("bcrun").arg(&f).env("MORO_NO_CACHE", "1").output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}


#[test]
fn beta7_unicode_ident() {
    let src = r##"
fn main() {
    let переменная = 41;
    print(переменная + 1);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "42");
    }
}

#[test]
fn beta7_int_literal_forms() {
    let src = r##"
fn main() {
    print(0xFF);
    print(0o17);
    print(0b101);
    print(1_000_000);
    print(0X10);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "255\n15\n5\n1000000\n16");
    }
}

#[test]
fn beta7_string_escapes() {
    let src = r##"
fn main() {
    print("a\u{41}b");
    print(len("x\0y"));
    print("héllo");
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "aAb\n3\nhéllo");
    }
}

#[test]
fn beta7_loop_sugar() {
    let src = r##"
fn main() {
    let mut i = 0;
    loop {
        i = i + 1;
        if i >= 3 { break; }
    }
    print(i);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "3");
    }
}


#[test]
fn beta7_repl_basic() {
    use std::io::Write;
    let input = "let x = 41;\nx + 1\nfn double(n: i32) -> i32 { return n * 2; }\ndouble(x)\nprint(x)\nexit\n";
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_moro"))
        .arg("repl")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "42\n82\n41");
}


#[test]
fn beta7_string_repeat() {
    let src = r##"
fn main() {
    print("ab" * 3);
    print(2 * "xy");
    print("x" * 0);
    let n: i64 = 2;
    print("z" * n);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "ababab\nxyxy\n\nzz");
    }
}

#[test]
fn beta7_string_repeat_negative_count() {
    let src = r##"
fn main() {
    print("ab" * -1);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("RuntimeError: string * count must be non-negative"), "stderr: {}", err);
    }
}

#[test]
fn beta7_build_skips_gcc_when_fresh() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() { print(42); }\n").unwrap();
    let exe = dir.join("prog.exe");
    let out1 = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(out1.status.success(), "stderr: {}", String::from_utf8_lossy(&out1.stderr));
    let mtime1 = std::fs::metadata(&exe).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let out2 = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(out2.status.success(), "stderr: {}", String::from_utf8_lossy(&out2.stderr));
    let mtime2 = std::fs::metadata(&exe).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime2, "second build should skip gcc and leave exe untouched");
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_runtime_error_has_span() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() {\n    print(\"start\");\n    let z: i64 = 0;\n    print(10 / z);\n}\n").unwrap();
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "start");
    let err = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(err.contains("test.moro:4:"), "stderr should carry file:line span: {}", err);
    assert!(err.contains(": RuntimeError: division by zero"), "stderr: {}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_index_assign_oob_has_span() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() {\n    let mut a: [i64] = [1, 2];\n    a[9] = 1;\n}\n").unwrap();
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success());
    let err = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(err.contains("test.moro:3:"), "stderr should carry file:line span: {}", err);
    assert!(err.contains(": RuntimeError: index out of bounds: 9 for len 2"), "stderr: {}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_nested_index_assign_oob_has_span() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() {\n    let mut a: [[i64]] = [[1, 2]];\n    a[0][5] = 9;\n}\n").unwrap();
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success());
    let err = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(err.contains("test.moro:3:9:"), "stderr should carry file:line:col span: {}", err);
    assert!(err.contains(": RuntimeError: index out of bounds: 5 for len 2"), "stderr: {}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_assert_runtime_error_has_span() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() {\n    assert(1 == 2, \"boom\");\n}\n").unwrap();
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(!run.status.success());
    let err = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(err.contains("test.moro:2:"), "stderr should carry file:line span: {}", err);
    assert!(err.contains(": RuntimeError: boom"), "stderr: {}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c_clone_error_type_name_matches_declared_width() {
    let cases: &[(&str, &str)] = &[
        ("fn main() {\n    let x: i64 = 5;\n    print(x.clone());\n}\n", "cannot call method 'clone' on i64"),
        ("fn main() {\n    let x: i32 = 5;\n    print(x.clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let x = 5;\n    print(x.clone());\n}\n", "cannot call method 'clone' on i64"),
        ("fn main() {\n    let a = [1, 2];\n    print(a[0].clone());\n}\n", "cannot call method 'clone' on i64"),
        ("fn main() {\n    let a: [i32] = [1, 2];\n    print(a[0].clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let f = fn(x: i64) -> i32 { return x; };\n    print(f(5).clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let y: i64 = 5;\n    let o: Option[i32] = Some(y);\n    print(match o { Some(v) => v, None => 0 }.clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let a: [[[i32]]] = [[[1]]];\n    print(a[0][0][0].clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let r: Result[i32, i64] = Err(5);\n    print(match r { Ok(_) => 0, Err(v) => v }.clone());\n}\n", "cannot call method 'clone' on i64"),
        ("fn main() {\n    let y: [i64] = [5];\n    let o: Option[[i32]] = Some(y);\n    print(match o { Some(v) => v[0], None => 0 }.clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let r: Result[Result[string, i32], i64] = Ok(Err(5));\n    print(match r { Ok(v) => match v { Ok(_) => 0, Err(x) => x }, Err(_) => 0 }.clone());\n}\n", "cannot call method 'clone' on i32"),
        ("fn main() {\n    let r: Result[string, Result[i32, i64]] = Err(Ok(5));\n    print(match r { Ok(_) => 0, Err(v) => match v { Ok(x) => x, Err(_) => 0 } }.clone());\n}\n", "cannot call method 'clone' on i32"),
    ];
    for (src, needle) in cases {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("test.moro");
        std::fs::write(&file, src).unwrap();
        let exe = dir.join("prog.exe");
        let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
        assert!(built.status.success(), "stderr: {}", String::from_utf8_lossy(&built.stderr));
        let run = Command::new(&exe).output().unwrap();
        assert!(!run.status.success());
        let err = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(err.contains(needle), "stderr should contain '{}': {}", needle, err);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn c_panicking_builtin_span_with_complex_args() {
    // Runtime-error span must come from the call site even when argument
    // evaluation (calls, arithmetic) would clobber the C span globals.
    let cases: &[(&str, &str, &str)] = &[
        (
            r#"fn main() {
    print(unwrap(get_none()));
}
fn get_none() -> Option[i64] { return None; }
"#,
            "test.moro:2:11:",
            "unwrap() called on None",
        ),
        (
            r#"fn main() {
    print(expect(get_none(), "missing"));
}
fn get_none() -> Option[i64] { return None; }
"#,
            "test.moro:2:11:",
            "expect(): missing",
        ),
        (
            r#"fn main() {
    print(repeat("x", -1));
}
"#,
            "test.moro:2:11:",
            "RuntimeError",
        ),
        (
            r#"fn main() {
    panic("a" + "b");
}
"#,
            "test.moro:2:5:",
            ": RuntimeError: ab",
        ),
    ];
    for (src, span, msg) in cases {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("test.moro");
        std::fs::write(&file, src).unwrap();
        let exe = dir.join("prog.exe");
        let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&file).arg("-o").arg(&exe).output().unwrap();
        assert!(built.status.success(), "build stderr: {}", String::from_utf8_lossy(&built.stderr));
        let run = Command::new(&exe).output().unwrap();
        assert!(!run.status.success());
        let err = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(err.contains(span), "stderr should carry span {}: {}", span, err);
        assert!(err.contains(msg), "stderr should carry {}: {}", msg, err);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn beta7_streaming_multifunction() {
    let src = r##"
fn main() {
    let p = Point { x: 3, y: 4 };
    print(p.sum_sq());
    print(p.describe());
    print(helper(10));
    print(Vec2 { x: 1, y: 2 }.mag2());
}
fn helper(n: i32) -> i32 { return later(n) * 2; }
struct Point { x: i32, y: i32 }
impl Point {
    pub fn sum_sq(self) -> i32 { return self.x * self.x + self.y * self.y; }
    fn describe(self) -> string { return "point"; }
}
struct Vec2 { x: i32, y: i32 }
impl Vec2 {
    pub fn mag2(self) -> i32 { return self.x * self.x + self.y * self.y; }
}
fn later(n: i32) -> i32 { return n + 1; }
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "25\npoint\n22\n5");
    }
}

#[test]
fn beta7_streaming_module_all_backends() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.moro"), r#"
pub struct Counter { n: i32 }
impl Counter {
    pub fn get(self) -> i32 { return self.n; }
    pub fn doubled(self) -> i32 { return self.n * 2; }
}
pub fn triple(x: i32) -> i32 { return x * 3; }
"#).unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, r#"
import "lib.moro" as lib;
fn main() {
    let c = lib.Counter { n: 21 };
    print(c.get());
    print(c.doubled());
    print(lib.triple(14));
}
"#).unwrap();
    let expected = "21\n42\n42";
    for mode in ["run", "bcrun"] {
        let out = Command::new(env!("CARGO_BIN_EXE_moro")).arg(mode).arg(&main).output().unwrap();
        assert!(out.status.success(), "{} stderr: {}", mode, String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), expected, "mode {}", mode);
    }
    let exe = dir.join("prog.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&main).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "build stderr: {}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim().replace("\r\n", "\n"), expected);
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn v15_qualified_enum_construct_errors() {
    let lib_src = "pub enum Choice<T> { Wrap(T), Empty }\npub fn unwrap9(c: Choice[i32]) -> i32 { match c { Choice::Wrap(v) => { return v; } Choice::Empty => { return 0; } } }\n";
    let cases: &[(&str, &[&str])] = &[
        ("let c = lib.Choice::Nope(1); print(0);", &["no variant", "Nope"]),
        ("let c = lib.Choice[i32, string]::Wrap(1); print(0);", &["expects 1 type argument"]),
        ("let c = foo.Choice::Wrap(1); print(0);", &["foo::Choice"]),
        ("let c = lib.Choice[string]::Wrap(1); print(0);", &["type mismatch", "expected string"]),
    ];
    for (body, needles) in cases {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.moro"), lib_src).unwrap();
        let main = dir.join("main.moro");
        std::fs::write(&main, format!("import \"lib.moro\" as lib;\nfn main() {{ {} }}\n", body)).unwrap();
        for mode in ["run", "bcrun"] {
            let out = Command::new(env!("CARGO_BIN_EXE_moro")).arg(mode).arg(&main).output().unwrap();
            assert!(!out.status.success(), "{} should fail for {}", mode, body);
            let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
            for n in *needles {
                assert!(err.contains(n), "{} missing {:?} in: {}", mode, n, err);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn v16_enum_cross_module_compare_errors() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, payload) in [("a.moro", "a"), ("b.moro", "b")] {
        std::fs::write(dir.join(file), format!("pub enum E<T> {{ Wrap(T), Empty }}\npub fn make() -> E[string] {{ return E::Wrap(\"{}\" ); }}\n", payload)).unwrap();
    }
    let main = dir.join("main.moro");
    std::fs::write(&main, "import \"a.moro\" as a;\nimport \"b.moro\" as b;\nfn main() { print(a.make() == b.make()); }\n").unwrap();
    for mode in ["run", "bcrun"] {
        let out = Command::new(env!("CARGO_BIN_EXE_moro")).arg(mode).arg(&main).output().unwrap();
        assert!(!out.status.success(), "{} should fail", mode);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("cannot compare"), "{} stderr: {}", mode, stderr);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn beta7_runtime_error_text_and_span() {
    let div_src = "fn main() { let a = 10; let b = 0; print(a / b); }\n";
    for out in [run_moro(div_src), run_moro_bcrun(div_src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("division by zero"), "{}", err);
        assert!(err.contains(".moro:1:"), "missing span: {}", err);
    }
    let oob_src = "fn main() { let xs = [1, 2]; print(xs[5]); }\n";
    for out in [run_moro(oob_src), run_moro_bcrun(oob_src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("index out of bounds"), "{}", err);
    }
    let none_src = "fn main() { let a: Option[i64] = None; print(unwrap(a)); }\n";
    for out in [run_moro(none_src), run_moro_bcrun(none_src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("unwrap() called on None"), "{}", err);
    }
}

#[test]
fn beta7_parse_int_nul_rejected() {
    let src = r#"fn main() { print(unwrap(parse_int("12\0x"))); }"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("invalid integer"), "{}", err);
    }
}

#[test]
fn beta7_imported_factory_method() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.moro"), "pub struct Counter { n: i64 }\nimpl Counter { pub fn get(self) -> i64 { return self.n; } }\npub fn make_counter() -> Counter { return Counter { n: 41 }; }\n").unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, "import \"lib.moro\" as lib;\nfn main() { let c = lib.make_counter(); print(c.get() + 1); }\n").unwrap();
    for mode in ["run", "bcrun"] {
        let out = Command::new(env!("CARGO_BIN_EXE_moro")).arg(mode).arg(&main).output().unwrap();
        assert!(out.status.success(), "{} stderr: {}", mode, String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "42");
    }
    let exe = dir.join("prog.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_moro")).arg("build").arg(&main).arg("-o").arg(&exe).output().unwrap();
    assert!(out.status.success(), "build stderr: {}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim().replace("\r\n", "\n"), "42");
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn beta8_map_ops() {
    let src = r##"
fn main() {
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "a", 1);
    map_insert(m, "a", 2);
    map_insert(m, "b", 3);
    print(len(m));
    print(unwrap(map_get(m, "a")));
    print(map_contains(m, "b"));
    print(unwrap(map_remove(m, "b")));
    print(len(m));
    print(is_none(map_get(m, "b")));
    let mut by_id: Map[i64, string] = map_new();
    map_insert(by_id, 7, "seven");
    print(unwrap(map_get(by_id, 7)));
    let mut copy = clone(m);
    map_insert(copy, "a", 99);
    print(unwrap(map_get(m, "a")));
    print(unwrap(map_get(copy, "a")));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "2\n2\ntrue\n3\n1\ntrue\nseven\n2\n99");
    }
}

#[test]
fn beta8_sort_sqrt() {
    let src = r##"
fn main() {
    let mut xs = [3, 1, 2];
    sort(xs);
    print(xs[0]);
    print(xs[2]);
    let mut ws = ["pear", "apple", "kiwi"];
    sort(ws);
    print(ws[0]);
    let mut fl = [2.5, 1.5, 3.5];
    sort(fl);
    print(fl[0]);
    print(sqrt(16.0));
    print(sqrt(2.0) > 1.41 && sqrt(2.0) < 1.42);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1\n3\napple\n1.5\n4\ntrue");
    }
}

#[test]
fn beta8_map_new_annotation_error() {
    let err = check_moro(r##"
fn main() {
    let m = map_new();
    print(len(m));
}
"##).unwrap_err();
    assert!(err.contains("requires a Map type annotation"), "err: {err}");
}


#[test]
fn beta9_fmt_basic() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main(){let x=41;print(x+1);}").unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg("--check").arg(&file).output().unwrap();
    assert!(!check.status.success(), "fmt --check should fail on ugly file");
    let fmt = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg(&file).output().unwrap();
    assert!(fmt.status.success(), "stderr: {}", String::from_utf8_lossy(&fmt.stderr));
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(formatted, "fn main() {\n    let x = 41;\n    print(x + 1);\n}\n");
    let check2 = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg("--check").arg(&file).output().unwrap();
    assert!(check2.status.success(), "fmt --check should pass after formatting");
    let run = Command::new(env!("CARGO_BIN_EXE_moro")).arg("run").arg(&file).output().unwrap();
    assert!(run.status.success(), "stderr: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn beta9_fmt_nested_block_comment() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    std::fs::write(&file, "fn main() {\n    let x: i64 = 1 /* outer /* inner */ still comment */ + 2;\n    print(x);\n}\n").unwrap();
    let fmt = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg(&file).output().unwrap();
    assert!(fmt.status.success(), "stderr: {}", String::from_utf8_lossy(&fmt.stderr));
    let check = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg("--check").arg(&file).output().unwrap();
    assert!(check.status.success(), "fmt --check should pass after formatting nested comment");
    let run = Command::new(env!("CARGO_BIN_EXE_moro")).arg("run").arg(&file).output().unwrap();
    assert!(run.status.success(), "stderr: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "3");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn beta9_fmt_broken_file_untouched() {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("test.moro");
    let src = "fn main() { let x: i64 = ; print(x); }\n";
    std::fs::write(&file, src).unwrap();
    let fmt = Command::new(env!("CARGO_BIN_EXE_moro")).arg("fmt").arg(&file).output().unwrap();
    assert!(!fmt.status.success(), "fmt should reject a syntactically broken file");
    assert!(String::from_utf8_lossy(&fmt.stderr).contains("ParseError"), "stderr: {}", String::from_utf8_lossy(&fmt.stderr));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), src, "broken file must stay unchanged");
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn beta_rc_i32_promotion() {
    let src = r##"
fn main() {
    print(2000000000 + 2000000000);
    let x: i32 = 2147483647;
    print(x + 1);
    print(100000 * 100000);
    print(2000000000 - -2000000000);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "4000000000\n2147483648\n10000000000\n4000000000");
    }
}


#[test]
fn beta_rc2_substring_bounds_text() {
    let src = r##"
fn main() {
    print(substring("ab", 1, 5));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(err.contains("substring() out of bounds: start=1, len=5, char_len=2"), "stderr: {err}");
    }
}


#[test]
fn beta_rc3_clamp_abs_replace_edges() {
    let src = r##"
fn main() {
    print(clamp(5, 10, 0));
    print(clamp(5, 0, 10));
    let x: i32 = -2147483647 - 1;
    print(abs(x));
    print(replace("abc", "", "X"));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "0\n5\n2147483648\nXaXbXcX");
    }
}


#[test]
fn beta_rc4_pow_minmax_edges() {
    let src = r##"
fn main() {
    print(pow(2, 62));
    print(pow(10, 19));
    print(max(1.0, sqrt(-1.0)));
    print(min(1.0, sqrt(-1.0)));
    print(abs(-0.0));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "4611686018427387904\n-8446744073709551616\n1\n1\n0");
    }
}


#[test]
fn beta_rc6_literal_match() {
    let src = r##"
fn classify(n: i64) -> string {
    match n {
        1 => { return "one"; }
        2 => { return "two"; }
        -1 => { return "neg one"; }
        _ => { return "other"; }
    }
}
fn main() {
    print(classify(1));
    print(classify(2));
    print(classify(-1));
    print(classify(9));
    let s = "b";
    match s {
        "a" => { print("A"); }
        "b" => { print("B"); }
        _ => { print("?"); }
    }
    let v = match true { true => 10, false => 20, _ => 30 };
    print(v);
    let w = match "x" { "x" => 1, _ => 2 };
    print(w);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "one\ntwo\nneg one\nother\nB\n10\n1");
    }
    let err = check_moro(r##"
fn main() {
    match 1 {
        "a" => { print("x"); }
        _ => { print("y"); }
    }
}
"##).unwrap_err();
    assert!(err.contains("does not match type"), "err: {err}");
    let err2 = check_moro(r##"
fn main() {
    match 1 {
        1 => { print("x"); }
    }
}
"##).unwrap_err();
    assert!(err2.contains("non-exhaustive match"), "err: {err2}");
}


#[test]
fn v12_user_enums() {
    let src = r##"
enum Color { Red, Green, Blue }
enum Shape { Circle(f64), Rect(f64, f64), Point }
enum Command { Move(i64), Quit }
enum IntList { Nil, Cons(i64, IntList) }
fn sum_list(xs: IntList) -> i64 {
    match xs {
        IntList::Nil => { return 0; }
        IntList::Cons(h, t) => { return h + sum_list(t); }
    }
}
fn main() {
    print(Color::Red);
    print(Color::Red == Color::Blue);
    print(Color::Red == Color::Red);
    print([Color::Red, Color::Blue]);
    let s = Shape::Rect(2.0, 3.0);
    match s {
        Shape::Circle(r) => { print(r); }
        Shape::Rect(w, h) => { print(w + h); }
        Shape::Point => { print(0.0); }
    }
    let v = match Color::Green { Color::Red => 1, Color::Green => 2, Color::Blue => 3 };
    print(v);
    match Command::Move(0) {
        Command::Move(0) => { print("at origin"); }
        Command::Move(n) => { print(n); }
        Command::Quit => { print("quit"); }
    }
    print(sum_list(IntList::Cons(1, IntList::Cons(2, IntList::Nil))));
    match Color::Blue { c => { print(c); } }
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "Red\nfalse\ntrue\n[Red, Blue]\n5\n2\nat origin\n3\nBlue");
    }
    let err = check_moro(r##"
fn main() { print(Color::Purple); }
enum Color { Red, Green, Blue }
"##).unwrap_err();
    assert!(err.contains("has no variant"), "err: {err}");
    let err2 = check_moro(r##"
enum Shape { Circle(f64), Point }
fn main() { print(Shape::Circle(1.0, 2.0)); }
"##).unwrap_err();
    assert!(err2.contains("variant 'Shape::Circle' expects 1 argument, got 2"), "err: {err2}");
    let err3 = check_moro(r##"
enum Color { Red, Green, Blue }
fn main() {
    match Color::Red {
        Color::Red => { print("r"); }
    }
}
"##).unwrap_err();
    assert!(err3.contains("non-exhaustive match"), "err: {err3}");
    let err4 = check_moro(r##"
enum Color { Red, Green, Blue }
fn main() { let c = Color {}; print(c); }
"##).unwrap_err();
    assert!(err4.contains("is an enum, not a struct"), "err: {err4}");
}

#[test]
fn v12_audit_fixes() {
    // v1.2 differential audit: operand/arg evaluation order left-to-right in all modes;
    // interpreter print() evaluates all args before printing.
    let src = r##"
fn p1() -> i32 { print("one"); return 1; }
fn p2() -> i32 { print("two"); return 2; }
fn p3() -> i32 { print("three"); return 3; }
fn main() {
    print(p1() + p2());
    print(p2(), p3());
    print(min(p2(), p1()));
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "one\ntwo\n3\ntwo\nthree\n2 3\ntwo\none\n1");
    }
    // C trim() trims Unicode whitespace (NBSP, em-space), matching Rust str::trim.
    // read_file/write_file errors are fixed language-independent texts in all backends.
    let src2 = r##"
fn main() {
    print("\u{a0}x\u{2003}".trim().len());
    match read_file("__missing_audit_8f3a9.moro") {
        Ok(c) => { print(c); }
        Err(e) => { print(e); }
    }
    match write_file("__missing_dir_8f3a9/out.moro", "x") {
        Ok(n) => { print("ok"); }
        Err(e) => { print(e); }
    }
}
"##;
    for out in [run_moro(src2), run_moro_bcrun(src2)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1\ncannot open file\ncannot open file for writing");
    }
    // Runtime errors carry the "RuntimeError: " prefix in interpreter and VM
    // (C backend aligned by audit; covered by parity harness).
    for build in [run_moro(r##"fn main() { assert(false, "one is not two"); }"##), run_moro_bcrun(r##"fn main() { assert(false, "one is not two"); }"##)] {
        assert!(!build.status.success());
        let stderr = String::from_utf8_lossy(&build.stderr);
        assert!(stderr.contains("RuntimeError: one is not two"), "stderr: {stderr}");
    }
    let out = run_moro(r##"fn main() { panic("boom"); }"##);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("RuntimeError: boom"), "stderr: {stderr}");
}

#[test]
fn v13_polish() {
    let src = r##"
struct Point { x: i64, y: i64 }
enum Color { Red, Green, Blue }
impl Color {
    fn code(self) -> i64 {
        match self {
            Color::Red => { return 1; }
            Color::Green => { return 2; }
            Color::Blue => { return 3; }
        }
    }
    fn red() -> Color { return Color::Red; }
}
fn main() {
    match parse_float("1.5") { Ok(v) => { print(v); } Err(e) => { print(e); } }
    match parse_float("0x1p4") { Ok(v) => { print(v); } Err(e) => { print(e); } }
    match "2.5".parse_float() { Ok(v) => { print(v); } Err(e) => { print(e); } }
    print(is_empty(""));
    print(is_empty([1]));
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "b", 2);
    map_insert(m, "a", 1);
    print(map_keys(m));
    print(map_values(m));
    print(m.keys());
    print(m.is_empty());
    let mut a = [1, 2, 3];
    reverse(a);
    print(a);
    a.reverse();
    print(a);
    let p = Point { x: 3, y: 4 };
    match p.clone() {
        Point { x, y } => { print(x + y); }
    }
    let v = match p.clone() { Point { x, .. } => x, _ => 0 };
    print(v);
    match p {
        Point {} => { print("any"); }
    }
    let c = Color::Red;
    print(c.clone() == Color::Red);
    print(Color::Blue.code());
    print(Color.red() == Color::Red);
}
"##;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1.5\ninvalid float\n2.5\ntrue\nfalse\n[b, a]\n[2, 1]\n[b, a]\nfalse\n[3, 2, 1]\n[1, 2, 3]\n7\n3\nany\ntrue\n3\ntrue");
    }
    let err = check_moro(r##"
struct Point { x: i64, y: i64 }
fn main() {
    let p = Point { x: 1, y: 2 };
    match p {
        Point { z } => { print(z); }
    }
}
"##).unwrap_err();
    assert!(err.contains("has no field 'z'"), "err: {err}");
    let err2 = check_moro(r##"fn main() { print(parse_float(42)); }"##).unwrap_err();
    assert!(err2.contains("parse_float() expects string"), "err: {err2}");
}

#[test]
fn clone_method_on_string_array_map() {
    let src = r#"
fn main() {
    let s: string = "abc";
    print(s.clone());
    print(s);
    let a: [i64] = [1, 2];
    print(a.clone());
    print(a);
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "k", 7);
    print(map_get(m.clone(), "k"));
    print(map_get(m, "k"));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "abc\nabc\n[1, 2]\n[1, 2]\nSome(7)\nSome(7)");
    }
}

#[test]
fn v15_generics() {
    let src = r#"fn id<T>(x: T) -> T { return x; }
struct Pair<T, U> { first: T, second: U }
impl Pair<T, U> {
    fn first(self) -> T { return self.first; }
}
fn swap<T, U>(p: Pair[T, U]) -> Pair[U, T] { return Pair[U, T] { first: p.second, second: p.first }; }
enum Choice<T> { Wrap(T), Empty }
fn main() {
    print(id(41) + 1);
    print(id("hi"));
    let p: Pair[i32, string] = Pair[i32, string] { first: 1, second: "x" };
    print(p.first());
    print(p.second);
    let q = Pair { first: 7, second: true };
    print(q.first());
    print(swap(p).first());
    let c = Choice::Wrap(9);
    match c {
        Choice::Wrap(v) => print(v),
        Choice::Empty => print(0),
    }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "42\nhi\n1\nx\n7\nx\n9");
    }
    let err = check_moro(r#"
struct Pair<T, U> { first: T, second: U }
fn main() { let p = Pair[i32, string] { first: 1, second: 2 }; print(p.first); }
"#).unwrap_err();
    assert!(err.contains("type mismatch for field 'second'"), "{err}");
    let err = check_moro(r#"
struct Pair<T, U> { first: T, second: U }
fn main() { let p = Pair[i32] { first: 1, second: "x" }; print(p.first); }
"#).unwrap_err();
    assert!(err.contains("expects 2 type argument"), "{err}");
}

#[test]
fn v15_generic_struct_value_flows() {
    // Generic type parameters instantiated with struct/enum values must
    // flow through generic methods/functions in the interpreter too
    // (return/param coercion used to reject `expected T, got Box`).
    let src = r#"struct Box<T> { val: T }
impl Box<T> { fn get(self) -> T { return self.val; } }
struct P { x: i64 }
fn id<T>(v: T) -> T { let y: T = v; return y; }
enum E { A(i64), B }
fn main() {
    let b: Box[Box[i64]] = Box { val: Box { val: 33 } };
    print(b.get().get());
    print(id(P { x: 5 }).x);
    match id(E::A(9)) { E::A(n) => print(n), E::B => print(0) }
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "33\n5\n9");
    }
}

#[test]
fn v15_generics_fixes() {
    // #1 generic fn as a value, instantiated per call with different types
    let src = r#"fn id<T>(x: T) -> T { return x; }
fn main() { let f = id; print(f(3)); print(f("s")); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3\ns");
    }
    // lambda inside a generic fn, typed with the enclosing type parameter
    let src = r#"fn apply<T>(x: T) -> T { let g = fn(y: T) -> T { return y; }; return g(x); }
fn main() { print(apply(5)); print(apply("z")); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "5\nz");
    }
    // #5 expected-return inference: annotated nothing() works, unannotated errors
    let src = r#"fn nothing<T>() -> Option[T] { return None; }
fn main() { let x: Option[i32] = nothing(); match x { Some(v) => print(v), None => print(0) } }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "0");
    }
    let err = check_moro(r#"
fn nothing<T>() -> Option[T] { return None; }
fn main() { let x = nothing(); print(match x { Some(v) => v, None => 0 }); }
"#).unwrap_err();
    assert!(err.contains("cannot infer"), "{err}");
    // #3 nested Self inside a container type
    let src = r#"struct Wrap<T> { v: T }
impl Wrap<T> { fn boxed(self) -> Option[Self] { return Some(self); } }
fn main() { let w = Wrap { v: 3 }; let o = w.boxed(); match o { Some(x) => print(x.v), None => print(0) } }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
    }
    // #4 explicit type arguments on enum construction
    let src = r#"enum Choice<T> { Wrap(T), Empty }
fn main() { let c = Choice[i32]::Wrap(9); match c { Choice::Wrap(v) => print(v), Choice::Empty => print(0) } }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "9");
    }
    let err = check_moro(r#"
enum Choice<T> { Wrap(T), Empty }
fn main() { let c = Choice[i32, string]::Wrap(9); match c { Choice::Wrap(v) => print(v), Choice::Empty => print(0) } }
"#).unwrap_err();
    assert!(err.contains("expects 1 type argument"), "{err}");
    let err = check_moro(r#"
enum Choice<T> { Wrap(T), Empty }
fn main() { let c = Choice[string]::Wrap(9); match c { Choice::Wrap(v) => print(v), Choice::Empty => print(0) } }
"#).unwrap_err();
    assert!(err.contains("type mismatch"), "{err}");
}

#[test]
fn v14_closures() {
    let cases: &[(&str, &str)] = &[
        (r#"fn main() { let add = fn(x: i64, y: i64) -> i64 { return x + y; }; print(add(2, 3)); }"#, "5"),
        (r#"fn main() { let mut n: i64 = 10; let f = fn(x: i64) -> i64 { return x + n; }; n = 99; print(f(1)); }"#, "11"),
        (r#"fn inc(x: i64) -> i64 { return x + 1; } fn main() { let g = inc; print(g(41)); }"#, "42"),
        (r#"fn main() { print((fn(x: i64) -> i64 { return x * 2; })(21)); }"#, "42"),
    ];
    for (src, expected) in cases {
        for out in [run_moro(src), run_moro_bcrun(src)] {
            assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), *expected);
        }
    }
    let err = check_moro(r#"fn main() { let f = fn(x: i64) { return x; }; }"#).unwrap_err();
    assert!(err.contains("lambda returning a value requires a return type annotation"), "{}", err);
    let err = check_moro(r#"fn main() { let a: [i64] = [1]; let b = a; let f = fn() -> i64 { return a[0]; }; print(f()); }"#).unwrap_err();
    assert!(err.contains("use of moved value"), "{}", err);
    let err = check_moro(r#"fn main() { let f = len; }"#).unwrap_err();
    assert!(err.contains("undefined variable"), "{}", err);
    let err = check_moro(r#"fn main() { let f = fn(x: i64) -> i64 { return f(x); }; }"#).unwrap_err();
    assert!(err.contains("unknown function"), "{}", err);
}

#[test]
fn match_struct_option_partition_exhaustive() {
    let src = r#"
struct P { x: Option[i64], y: i64 }
enum E { A(Option[i64]), B(string) }
fn get_p(p: P) -> i64 {
    return match p {
        P { x: Some(v), y } => v * 10 + y,
        P { x: None, y } => -y,
    };
}
fn get_e(e: E) -> i64 {
    return match e {
        E::A(Some(v)) => v,
        E::A(None) => -1,
        E::B(s) => len(s),
    };
}
fn main() {
    print(get_p(P { x: Some(4), y: 2 }));
    print(get_p(P { x: None, y: 7 }));
    print(get_e(E::A(Some(21))));
    print(get_e(E::A(None)));
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "42\n-7\n21\n-1");
    }
    // Missing None arm must still be rejected.
    let err = check_moro(r#"
struct P { x: Option[i64] }
fn main() { let p: P = P { x: Some(1) }; return match p { P { x: Some(v) } => v }; }"#).unwrap_err();
    assert!(err.contains("non-exhaustive"), "{err}");
}

#[test]
fn examples_run() {
    fn collect(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().map(|e| e == "moro").unwrap_or(false) {
                out.push(path);
            }
        }
    }
    let examples = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files = Vec::new();
    collect(&examples, &mut files);
    files.sort();
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let work = std::env::temp_dir().join(format!("moro_test_{}_{}", std::process::id(), id));
    std::fs::create_dir_all(&work).unwrap();
    let mut ran = 0usize;
    for file in &files {
        let src = std::fs::read_to_string(file).unwrap();
        if !src.contains("fn main") { continue; }
        ran += 1;
        let out = Command::new(env!("CARGO_BIN_EXE_moro"))
            .arg("run")
            .arg(file)
            .current_dir(&work)
            .output()
            .unwrap();
        assert!(out.status.success(), "example {} failed: {}", file.display(), String::from_utf8_lossy(&out.stderr));
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(ran >= 10, "expected at least 10 runnable examples, ran {ran}");
}

#[test]
fn v20_inheritance_multiple_bases_and_override() {
    let src = r#"
class A {
    x: i64
    fn who(self) -> string { return "A"; }
    fn get_x(self) -> i64 { return self.x; }
    fn set(mut self, v: i64) -> Self { self.x = v; return self; }
    fn val(self) -> i64 { return self.x; }
}
class C {
    y: i64
    fn get_y(self) -> i64 { return self.y; }
}
class D(A, C) {
    z: i64
    fn val(self) -> i64 { return self.x * 10; }
}
fn main() {
    let mut d = D { x: 1, y: 2, z: 3 };
    print(d.who());
    print(d.get_x());
    print(d.get_y());
    print(d.z);
    print(d.val());
    d = d.set(7);
    print(d.val());
}
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "A\n1\n2\n3\n10\n70");
    }
}

#[test]
fn v20_inheritance_transitive_and_generic() {
    let src = r#"
class A { x: i64 fn get_x(self) -> i64 { return self.x; } }
class B(A) { y: i64 }
class C(B) { z: i64 }
fn main() { let c = C { x: 1, y: 2, z: 3 }; print(c.get_x()); print(c.x + c.y + c.z); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "1\n6");
    }
    let src = r#"
class Base<T> { v: T fn get(self) -> T { return self.v; } }
class Box<T>(Base) { extra: T }
fn main() { let b = Box[i64] { v: 42, extra: 1 }; print(b.get()); print(b.v); }
"#;
    for out in [run_moro(src), run_moro_bcrun(src)] {
        assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n"), "42\n42");
    }
}

#[test]
fn v20_inheritance_errors() {
    let e = check_moro("class B(Nope) { y: i64 }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("unknown base type 'Nope'"), "{}", e);
    let e = check_moro("class A(B) { x: i64 }\nclass B(A) { y: i64 }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("cyclic base chain"), "{}", e);
    let e = check_moro("class A { x: i64 }\nclass B(A) { x: i64 }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("duplicate field 'x'"), "{}", e);
    let e = check_moro("class A { x: i64 fn get(self) -> i64 { return self.x; } }\nclass B(A) { fn get(self, extra: i64) -> i64 { return extra; } }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("incompatible signature"), "{}", e);
    let e = check_moro("class A { x: i64 fn val(self) -> i64 { return 1; } }\nclass C { y: i64 fn val(self) -> i64 { return 2; } }\nclass D(A, C) { z: i64 }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("inherited from multiple bases"), "{}", e);
    let e = check_moro("enum E { A(i64) }\nclass B(E) { y: i64 }\nfn main() { print(1); }").unwrap_err();
    assert!(e.contains("is not a struct or class"), "{}", e);
}
