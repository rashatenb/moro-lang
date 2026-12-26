use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(1000);

fn moro_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_moro"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "moro_parity_{}_{}_{}",
        std::process::id(),
        tag,
        id
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn normalize(s: &[u8]) -> String {
    String::from_utf8_lossy(s)
        .replace("\r\n", "\n")
        .trim()
        .to_string()
}

fn find_gcc() -> Option<PathBuf> {
    if Command::new("gcc").arg("--version").output().is_ok() {
        return Some(PathBuf::from("gcc"));
    }
    let candidates = [
        r"C:\Users\User\Desktop\mingw64\bin\gcc.exe",
        r"C:\mingw64\bin\gcc.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn with_gcc_path(cmd: &mut Command) {
    let Some(gcc) = find_gcc() else { return };
    if gcc.is_absolute()
        && let Some(bin) = gcc.parent() {
            let mut paths = vec![bin.to_path_buf()];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
}

fn run_interp(dir: &Path, main: &str) -> Result<String, String> {
    let path = dir.join("main.moro");
    std::fs::write(&path, main).unwrap();
    let out = moro_bin().arg("run").arg(&path).output().unwrap();
    if !out.status.success() {
        return Err(format!("run failed: {}", normalize(&out.stderr)));
    }
    Ok(normalize(&out.stdout))
}

fn run_bcrun(dir: &Path, main: &str) -> Result<String, String> {
    let path = dir.join("main.moro");
    std::fs::write(&path, main).unwrap();
    let out = moro_bin().arg("bcrun").arg(&path).output().unwrap();
    if !out.status.success() {
        return Err(format!("bcrun failed: {}", normalize(&out.stderr)));
    }
    Ok(normalize(&out.stdout))
}

fn run_bcbuild_file(dir: &Path, main: &str) -> Result<String, String> {
    let path = dir.join("main.moro");
    let bc = dir.join("main.morobc");
    std::fs::write(&path, main).unwrap();
    let build = moro_bin()
        .arg("bcbuild")
        .arg(&path)
        .arg("-o")
        .arg(&bc)
        .output()
        .unwrap();
    if !build.status.success() {
        return Err(format!("bcbuild failed: {}", normalize(&build.stderr)));
    }
    let out = moro_bin().arg("bcrun").arg(&bc).output().unwrap();
    if !out.status.success() {
        return Err(format!("bcrun .morobc failed: {}", normalize(&out.stderr)));
    }
    Ok(normalize(&out.stdout))
}

fn run_build_exe(dir: &Path, main: &str) -> Result<String, String> {
    let path = dir.join("main.moro");
    let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&path, main).unwrap();
    let mut build = moro_bin();
    build.arg("build").arg(&path).arg("-o").arg(&exe);
    with_gcc_path(&mut build);
    let build_out = build.output().unwrap();
    if !build_out.status.success() {
        return Err(format!("build failed: {}", normalize(&build_out.stderr)));
    }
    let mut run = Command::new(&exe);
    with_gcc_path(&mut run);
    let out = run.output().unwrap();
    if !out.status.success() {
        return Err(format!("exe run failed: {}", normalize(&out.stderr)));
    }
    Ok(normalize(&out.stdout))
}

fn assert_parity(name: &str, main: &str) {
    let dir = temp_dir(name);
    let interp = run_interp(&dir, main).unwrap_or_else(|e| panic!("{name}: {e}"));
    let bcrun = run_bcrun(&dir, main).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(interp, bcrun, "{name}: run vs bcrun mismatch");
    let bcfile = run_bcbuild_file(&dir, main).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(interp, bcfile, "{name}: run vs bcbuild+bcrun mismatch");

    if find_gcc().is_some() {
        let exe = run_build_exe(&dir, main).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(interp, exe, "{name}: run vs build+exe mismatch");
    } else {
        eprintln!("parity {name}: skipping build+exe (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_parity_module(name: &str, module_name: &str, module_src: &str, main: &str) {
    let dir = temp_dir(name);
    std::fs::write(dir.join(module_name), module_src).unwrap();
    std::fs::write(dir.join("main.moro"), main).unwrap();

    let run_out = moro_bin().arg("run").arg(dir.join("main.moro")).output().unwrap();
    assert!(run_out.status.success(), "{name} run: {}", normalize(&run_out.stderr));
    let interp = normalize(&run_out.stdout);

    let bcrun_out = moro_bin().arg("bcrun").arg(dir.join("main.moro")).output().unwrap();
    assert!(bcrun_out.status.success(), "{name} bcrun: {}", normalize(&bcrun_out.stderr));
    assert_eq!(interp, normalize(&bcrun_out.stdout), "{name}: run vs bcrun");

    let bc = dir.join("main.morobc");
    let bcbuild = moro_bin().arg("bcbuild").arg(dir.join("main.moro")).arg("-o").arg(&bc).output().unwrap();
    assert!(bcbuild.status.success(), "{name} bcbuild: {}", normalize(&bcbuild.stderr));
    let bc_out = moro_bin().arg("bcrun").arg(&bc).output().unwrap();
    assert!(bc_out.status.success(), "{name} bcrun bc: {}", normalize(&bc_out.stderr));
    assert_eq!(interp, normalize(&bc_out.stdout), "{name}: run vs bcfile");

    if find_gcc().is_some() {
        let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
        let mut build = moro_bin();
        build.arg("build").arg(dir.join("main.moro")).arg("-o").arg(&exe);
        with_gcc_path(&mut build);
        let build_out = build.output().unwrap();
        assert!(build_out.status.success(), "{name} build: {}", normalize(&build_out.stderr));
        let mut run = Command::new(&exe);
        with_gcc_path(&mut run);
        let exe_out = run.output().unwrap();
        assert!(exe_out.status.success(), "{name} exe: {}", normalize(&exe_out.stderr));
        assert_eq!(interp, normalize(&exe_out.stdout), "{name}: run vs exe");
    } else {
        eprintln!("parity {name}: skipping build+exe (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_parity_modules(name: &str, modules: &[(&str, &str)], main: &str) {
    let dir = temp_dir(name);
    for (fname, src) in modules {
        std::fs::write(dir.join(fname), src).unwrap();
    }
    std::fs::write(dir.join("main.moro"), main).unwrap();

    let run_out = moro_bin().arg("run").arg(dir.join("main.moro")).output().unwrap();
    assert!(run_out.status.success(), "{name} run: {}", normalize(&run_out.stderr));
    let interp = normalize(&run_out.stdout);

    let bcrun_out = moro_bin().arg("bcrun").arg(dir.join("main.moro")).output().unwrap();
    assert!(bcrun_out.status.success(), "{name} bcrun: {}", normalize(&bcrun_out.stderr));
    assert_eq!(interp, normalize(&bcrun_out.stdout), "{name}: run vs bcrun");

    let bc = dir.join("main.morobc");
    let bcbuild = moro_bin().arg("bcbuild").arg(dir.join("main.moro")).arg("-o").arg(&bc).output().unwrap();
    assert!(bcbuild.status.success(), "{name} bcbuild: {}", normalize(&bcbuild.stderr));
    let bc_out = moro_bin().arg("bcrun").arg(&bc).output().unwrap();
    assert!(bc_out.status.success(), "{name} bcrun bc: {}", normalize(&bc_out.stderr));
    assert_eq!(interp, normalize(&bc_out.stdout), "{name}: run vs bcfile");

    if find_gcc().is_some() {
        let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
        let mut build = moro_bin();
        build.arg("build").arg(dir.join("main.moro")).arg("-o").arg(&exe);
        with_gcc_path(&mut build);
        let build_out = build.output().unwrap();
        assert!(build_out.status.success(), "{name} build: {}", normalize(&build_out.stderr));
        let mut run = Command::new(&exe);
        with_gcc_path(&mut run);
        let exe_out = run.output().unwrap();
        assert!(exe_out.status.success(), "{name} exe: {}", normalize(&exe_out.stderr));
        assert_eq!(interp, normalize(&exe_out.stdout), "{name}: run vs exe");
    } else {
        eprintln!("parity {name}: skipping build+exe (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_v16_enum_assign_eq_module() {
    assert_parity_module("v16_enum_assign_eq", "lib.moro", r#"
pub enum Choice<T> { Wrap(T), Empty }
pub fn makeS() -> Choice[string] { return Choice::Wrap("m"); }
pub fn unwrapS(c: Choice[string]) -> string { match c { Choice::Wrap(v) => { return v; } Choice::Empty => { return ""; } } }
"#, r#"
import "lib.moro" as lib;
fn main() {
    print(lib.unwrapS(Choice[string]::Wrap("x")));
    let c: Choice[string] = lib.makeS();
    match c { Choice::Wrap(v) => print(v), Choice::Empty => print("empty") }
    print(lib.Choice[string]::Wrap("x") == Choice[string]::Wrap("x"));
    print(Choice[string]::Wrap("x") == lib.Choice[string]::Wrap("x"));
    print(lib.Choice[string]::Wrap("x") == lib.makeS());
    print(lib.Choice[string]::Wrap("x") == lib.Choice[string]::Wrap("x"));
}
"#);
}

#[test]
fn parity_v16_fn_origin_collision() {
    assert_parity_modules("v16_fn_origin_collision", &[
        ("a.moro", r#"
pub fn base() -> i32 { return 1; }
pub fn helper() -> i32 { return base(); }
pub fn run() -> i32 { let f = helper; return f(); }
"#),
        ("b.moro", r#"
pub fn base() -> i32 { return 2; }
pub fn helper() -> i32 { return base(); }
pub fn run() -> i32 { let f = helper; return f(); }
"#),
    ], r#"
import "a.moro" as a;
import "b.moro" as b;
fn main() {
    print(a.run());
    print(b.run());
}
"#);
}

#[test]
fn parity_v16_enum_cross_name_neq() {
    assert_parity_module(
        "v16_enum_cross_name_neq",
        "lib.moro",
        r#"pub enum Choice<T> { Wrap(T), Empty }
pub fn makeS() -> Choice[string] { return Choice::Wrap("x"); }
"#,
        r#"import "lib.moro" as lib;
fn main() {
    print(lib.Choice[string]::Wrap("x") != Choice[string]::Wrap("x"));
    print(lib.Choice[string]::Wrap("x") != Choice[string]::Wrap("y"));
    print(Choice[string]::Wrap("x") != lib.Choice[string]::Wrap("x"));
}
"#,
    );
}

#[test]
fn parity_module_plain_calls_two_modules_same_name() {
    assert_parity_modules("plain_two_modules_same_name", &[
        ("a.moro", r#"
pub fn helper() -> i32 { return 1; }
pub fn run() -> i32 { return helper(); }
"#),
        ("b.moro", r#"
pub fn helper() -> i32 { return 2; }
pub fn run() -> i32 { return helper(); }
"#),
    ], r#"
import "a.moro" as a;
import "b.moro" as b;
fn main() {
    print(a.run());
    print(b.run());
}
"#);
}

#[test]
fn parity_match_expr_block_arms() {
    assert_parity("match_expr_block_arms", r#"
enum Choice<T> { Wrap(T), Empty }
fn classify(x: i32) -> string {
    return match x {
        0 => { "zero" },
        1 => { let y = x + 1; "one" },
        _ => "other",
    };
}
fn main() {
    let c: Choice[i32] = Choice::Wrap(3);
    let r = match c {
        Choice::Wrap(v) => { let y = v + 1; y * 10 },
        Choice::Empty => { 0 },
    };
    print(r);
    print(classify(0));
    print(classify(1));
    print(classify(5));
    let o: Option[i32] = None;
    let d = match o {
        Some(v) => { v },
        None => { let z = 42; z },
    };
    print(d);
}
"#);
}

#[test]
fn parity_v17_string_case_repeat() {
    assert_parity("v17_string_case_repeat", r#"
fn main() {
    print(to_upper("Hello"));
    print(to_lower("HeLLo"));
    print(repeat("ab", 3));
    print(repeat("x", 0) == "");
    print(to_upper("привет"));
    print(to_lower("ПРИВЕТ"));
}
"#);
}

#[test]
fn parity_polish_repeat_i32_unicode_case() {
    assert_parity("polish_repeat_unicode", r#"
fn main() {
    let m: i32 = 3;
    print(repeat("ab", m));
    print(repeat("x", 0));
    print(to_upper("ßa ﬀ ΣΣ ς σς"));
    print(to_lower("ΣΣ ς σς İ"));
}
"#);
}

#[test]
fn parity_polish_float_format_and_div_overflow() {
    assert_parity("polish_float_format_and_div_overflow", r#"
fn main() {
    print(0.1 + 0.2);
    print(2.0 / 3.0);
    print(1.0);
    print(parse_float("5e-324"));
    print(parse_float("1e21"));
    print(parse_float("inf"));
    print(parse_float("NaN"));
    print(0.0 / -1.0);
    let a: i32 = -2147483647 - 1;
    let m: i32 = -1;
    print(a / m);
    print(a % m);
    let b: i64 = -9223372036854775807 - 1;
    let n: i64 = -1;
    print(b / n);
    print(b % n);
}
"#);
}

#[test]
fn parity_polish_i32_widening() {
    assert_parity(
        "polish_i32_widening",
        r#"fn main() {
    let a: i32 = 2147483647;
    let b: i32 = 1;
    let m: i32 = -2147483647 - 1;
    let c: i32 = 65536;
    let two: i32 = 2;
    let e: i32 = 31;
    print(a + b);
    print(c * c);
    print(-m);
    print(pow(two, e));
    let r: i32 = a + b;
    print(r);
}
"#,
    );
}

#[test]
fn parity_neg_i64_min_wrap() {
    assert_parity(
        "neg_i64_min_wrap",
        r#"fn main() {
    let b: i64 = -9223372036854775807 - 1;
    print(-b);
}
"#,
    );
}

#[test]
fn parity_min_max_signed_zero() {
    assert_parity(
        "min_max_signed_zero",
        r#"fn main() {
    let inf: f64 = 1e308 * 10.0;
    let nan: f64 = inf - inf;
    print(min(nan, 1.0));
    print(min(1.0, nan));
    print(max(nan, 1.0));
    print(max(1.0, nan));
    print(clamp(nan, 0.0, 10.0));
    print(max(-0.0, 0.0));
    print(max(0.0, -0.0));
    print(min(-0.0, 0.0));
    print(min(0.0, -0.0));
    print(clamp(-0.0, -0.0, 0.0));
    print(clamp(0.0, 0.0, -0.0));
    let mut s: [f64] = [nan, 3.0, -0.0, 0.0, -1.0];
    sort(s);
    print(s);
}
"#,
    );
}

#[test]
fn parity_shadowing() {
    assert_parity(
        "shadowing",
        r#"fn main() {
    let x: i64 = 1;
    print(x);
    let x: i64 = 2;
    print(x);
    let x: i64 = x + 10;
    print(x);
    if true {
        let x: i64 = 99;
        print(x);
        let x: i64 = x + 1;
        print(x);
    }
    print(x);
    let s: string = "a";
    print(s);
    let s: string = "bb";
    print(s);
    for i in 0..3 {
        let i: i64 = i * 10;
        print(i);
    }
    let i: i64 = 777;
    for i in 0..3 { print(i); }
    print(i);
    for j in 0..2 { print(j); }
    for j in 10..12 { print(j); }
}
"#,
    );
}

#[test]
fn parity_int_overflow_wraps() {
    assert_parity(
        "int_overflow_wraps",
        r#"fn main() {
    let mx: i64 = 9223372036854775807;
    let mn: i64 = -9223372036854775807 - 1;
    print(mx + mx);
    print(mx + 1);
    print(mn - 1);
    print(mx * 2);
    print(3037000500 * 3037000500);
    print(mn * -1);
    print(pow(2, 63));
    print(pow(10, 19));
    print(pow(-2, 63));
    let a: i32 = 2147483647;
    print(a + 1);
    print(a * 2);
    let two: i32 = 2;
    let e31: i32 = 31;
    print(pow(two, e31));
    print(-mn);
    print(abs(mn));
}
"#,
    );
}

#[test]
fn parity_i32_min_return_neg_abs() {
    assert_parity(
        "i32_min_return_neg_abs",
        r#"fn getmin() -> i32 {
    return -2147483647 - 1;
}
fn main() {
    let m: i32 = getmin();
    print(-m);
    print(abs(m));
    print(m);
}
"#,
    );
}

#[test]
fn parity_pow_huge_exp_and_clamp_neg() {
    assert_parity(
        "pow_huge_exp_and_clamp_neg",
        r#"fn main() {
    print(pow(2, 4294967296));
    print(pow(1, 4294967296));
    print(pow(-1, 4294967297));
    let m: i32 = -2147483647 - 1;
    let lo: i32 = 0;
    let hi: i32 = 10;
    print(clamp(-m, lo, hi));
}
"#,
    );
}

#[test]
fn parity_basics() {
    assert_parity("basics", r#"
fn add(a: i32, b: i32) -> i32 { return a + b; }
fn main() {
    let x = add(2, 3);
    let mut y = 1;
    while y < 4 { y = y + 1; }
    if x == 5 { print(x); } else { print(0); }
    print(y);
}
"#);
}

#[test]
fn parity_arrays_option_result_match() {
    assert_parity("arrays_option_result", r#"
fn main() {
    let mut a: [i32] = [1, 2];
    push(a, 3);
    print(len(a));
    print(pop(a));
    print(pop(a));
    print(pop(a));
    print(pop(a));

    let o: Option[i32] = Some(5);
    let n: Option[i32] = None;
    let x = match o { Some(v) => v + 1, None => 0 };
    print(x);
    print(unwrap_or(n, 7));
    let r: Result[i32, string] = Ok(9);
    print(is_ok(r));
}
"#);
}

#[test]
fn parity_struct_class_impl_self() {
    assert_parity("struct_class_impl", r#"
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
    let mut c = Counter.new(0);
    c = c.inc();
    c = c.inc();
    print(c.get());
}
"#);
}

#[test]
fn parity_import_module() {
    assert_parity_module(
        "import_module",
        "math.moro",
        r#"
pub fn add(a: i32, b: i32) -> i32 { return a + b; }
pub struct Point { x: i32, y: i32 }
impl Point { pub fn sum(self) -> i32 { return self.x + self.y; } }
"#,
        r#"
import "math.moro" as math;
fn main() {
    let p = math.Point { x: 2, y: 3 };
    print(math.add(1, 4));
    print(p.sum());
}
"#,
    );
}

#[test]
fn parity_generics() {
    assert_parity("generics", r#"fn id<T>(x: T) -> T { return x; }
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
"#);
}

#[test]
fn parity_generics_module() {
    assert_parity_module(
        "generics_module",
        "lib.moro",
        r#"pub struct Pair<T, U> { first: T, second: U }
pub fn first_of<T, U>(p: Pair[T, U]) -> T { return p.first; }
pub fn make<T>(v: T) -> Pair[T, i32] { return Pair[T, i32] { first: v, second: 3 }; }
"#,
        r#"import "lib.moro" as lib;
fn main() {
    let p: lib.Pair[string, i32] = lib.Pair[string, i32] { first: "abc", second: 5 };
    print(p.second);
    print(lib.first_of(p));
    let q = lib.make(2.5);
    print(q.first);
    print(q.second);
}
"#,
    );
}

#[test]
fn parity_generics_fixes() {
    assert_parity("generics_fixes", r#"fn id<T>(x: T) -> T { return x; }
fn apply<T>(x: T) -> T { let g = fn(y: T) -> T { return y; }; return g(x); }
fn nothing<T>() -> Option[T] { return None; }
struct Wrap<T> { v: T }
impl Wrap<T> { fn boxed(self) -> Option[Self] { return Some(self); } }
enum Choice<T> { Wrap(T), Empty }
fn main() {
    let f = id;
    print(f(3));
    print(f("s"));
    print(apply(5));
    print(apply("z"));
    let x: Option[i32] = nothing();
    match x { Some(v) => print(v), None => print(0) }
    let w = Wrap { v: 3 };
    match w.boxed() { Some(b) => print(b.v), None => print(0) }
    let c = Choice[i32]::Wrap(9);
    match c { Choice::Wrap(v) => print(v), Choice::Empty => print(0) }
}
"#);
}

#[test]
fn parity_generics_imported_enum() {
    assert_parity_module(
        "generics_imported_enum",
        "lib.moro",
        r#"pub enum Choice<T> { Wrap(T), Empty }
pub fn make9() -> Choice[i32] { return Choice::Wrap(9); }
pub fn unwrap9(c: Choice[i32]) -> i32 { match c { Choice::Wrap(v) => { return v; } Choice::Empty => { return 0; } } }
"#,
        r#"import "lib.moro" as lib;
fn main() {
    let c: lib.Choice[i32] = lib.make9();
    match c { Choice::Wrap(v) => print(v), Choice::Empty => print(0) }
    print(lib.unwrap9(lib.make9()));
}
"#,
    );
}

#[test]
fn parity_qualified_enum_construct() {
    assert_parity_module(
        "qualified_enum_construct",
        "lib.moro",
        r#"pub enum Choice<T> { Wrap(T), Empty }
pub fn make9() -> Choice[i32] { return Choice::Wrap(9); }
pub fn unwrap9(c: Choice[i32]) -> i32 { match c { Choice::Wrap(v) => { return v; } Choice::Empty => { return 0; } } }
"#,
        r#"import "lib.moro" as lib;
fn main() {
    match lib.Choice[i32]::Wrap(7) { lib.Choice::Wrap(v) => print(v), lib.Choice::Empty => print(0) }
    print(lib.unwrap9(lib.Choice::Wrap(5)));
    print(lib.unwrap9(lib.make9()));
    let d: lib.Choice[i32] = lib.Choice::Empty;
    match d { Choice::Wrap(v) => print(v), Choice::Empty => print(42) }
    match Choice::Wrap(11) { lib.Choice::Wrap(v) => print(v), lib.Choice::Empty => print(0) }
}
"#,
    );
}

#[test]
fn parity_module_plain_calls_and_fn_values() {
    assert_parity_module(
        "module_plain_calls",
        "lib.moro",
        r#"
pub fn helper(x: i32) -> i32 { return x + 1; }
pub fn direct(x: i32) -> i32 { return helper(x); }
pub fn via_value(x: i32) -> i32 {
    let f = helper;
    return f(x);
}
pub fn via_invoke(x: i32) -> i32 {
    let f = helper;
    return f(x) + helper(x);
}
"#,
        r#"
import "lib.moro" as lib;
fn main() {
    print(lib.direct(1));
    print(lib.via_value(1));
    print(lib.via_invoke(1));
}
"#,
    );
}

#[test]
fn parity_closure_capture_snapshot() {
    assert_parity("closure_capture_snapshot", r#"
fn main() {
    let mut m: Map[string, i32] = map_new();
    map_insert(m, "k", 1);
    let f = fn() -> i32 {
        map_insert(m, "k", 2);
        let v = map_get(m, "k");
        return match v { Some(x) => x, None => 0 };
    };
    print(f());
    let outside = map_get(m, "k");
    print(match outside { Some(x) => x, None => 0 });
    print(f());
    let mut a: [i32] = [1];
    let g = fn() -> i32 {
        push(a, 9);
        return a[1];
    };
    print(g());
    print(len(a));
    print(g());
}
"#);
}

#[test]
fn parity_strings_clone_index_break_continue() {
    assert_parity("strings_clone_index", r#"
fn main() {
    let s = "hi";
    print(len(s));
    let s2 = clone(s);
    print(s);
    print(s2);

    let mut a: [i32] = [10, 20, 30];
    a[1] = 99;
    print(a[1]);
    print(len(a));

    let mut i = 0;
    let mut sum = 0;
    while i < 10 {
        i = i + 1;
        if i == 3 { continue; }
        if i == 6 { break; }
        sum = sum + i;
    }
    print(sum);
}
"#);
}

#[test]
fn parity_option_result_helpers_and_copy() {
    assert_parity("option_result_helpers_copy", r#"
fn main() {
    let o: Option[i32] = Some(5);
    let n: Option[i32] = None;
    print(is_some(o));
    print(is_none(o));
    print(is_some(n));
    print(is_none(n));
    print(unwrap_or(n, 42));

    let r: Result[i32, string] = Ok(7);
    let e: Result[i32, string] = Err("bad");
    print(is_ok(r));
    print(is_err(r));
    print(is_ok(e));
    print(is_err(e));

    let x: Option[i32] = Some(1);
    let y = x;
    print(x);
    print(y);
}
"#);
}

fn assert_runtime_error_parity(name: &str, main: &str, needle: &str) {
    let dir = temp_dir(name);
    let path = dir.join("main.moro");
    std::fs::write(&path, main).unwrap();

    let check_case = |label: &str, out: std::process::Output| {
        assert!(!out.status.success(), "{name} {label}: expected failure");
        let combined = format!("{}\n{}", normalize(&out.stdout), normalize(&out.stderr));
        assert!(
            combined.to_lowercase().contains(&needle.to_lowercase()),
            "{name} {label}: expected '{needle}' in output, got: {combined}"
        );
    };

    let run_out = moro_bin().arg("run").arg(&path).output().unwrap();
    check_case("run", run_out);

    let bcrun_out = moro_bin().arg("bcrun").arg(&path).output().unwrap();
    check_case("bcrun", bcrun_out);

    let bc = dir.join("main.morobc");
    let bcbuild = moro_bin().arg("bcbuild").arg(&path).arg("-o").arg(&bc).output().unwrap();
    assert!(bcbuild.status.success(), "{name} bcbuild: {}", normalize(&bcbuild.stderr));
    let bc_out = moro_bin().arg("bcrun").arg(&bc).output().unwrap();
    check_case("bcrun .morobc", bc_out);

    if find_gcc().is_some() {
        let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
        let mut build = moro_bin();
        build.arg("build").arg(&path).arg("-o").arg(&exe);
        with_gcc_path(&mut build);
        let build_out = build.output().unwrap();
        assert!(build_out.status.success(), "{name} build: {}", normalize(&build_out.stderr));
        let mut run = Command::new(&exe);
        with_gcc_path(&mut run);
        let exe_out = run.output().unwrap();
        check_case("build+exe", exe_out);
    } else {
        eprintln!("parity {name}: skipping build+exe (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_runtime_division_by_zero() {
    assert_runtime_error_parity("div0", r#"
fn main() {
    let x = 1 / 0;
    print(x);
}
"#, "division by zero");
}

#[test]
fn parity_runtime_index_out_of_bounds() {
    assert_runtime_error_parity("bounds", r#"
fn main() {
    let a: [i32] = [1, 2, 3];
    print(a[3]);
}
"#, "index out of bounds");
}

fn assert_compile_error_parity(name: &str, main: &str, needle: &str) {
    let dir = temp_dir(name);
    let path = dir.join("main.moro");
    std::fs::write(&path, main).unwrap();

    let check_case = |label: &str, out: std::process::Output| {
        assert!(!out.status.success(), "{name} {label}: expected failure");
        let combined = format!("{}\n{}", normalize(&out.stdout), normalize(&out.stderr));
        assert!(
            combined.to_lowercase().contains(&needle.to_lowercase()),
            "{name} {label}: expected '{needle}' in output, got: {combined}"
        );
    };

    let run_out = moro_bin().arg("run").arg(&path).output().unwrap();
    check_case("run", run_out);

    let bcrun_out = moro_bin().arg("bcrun").arg(&path).output().unwrap();
    check_case("bcrun", bcrun_out);

    let bc = dir.join("main.morobc");
    let bcbuild = moro_bin().arg("bcbuild").arg(&path).arg("-o").arg(&bc).output().unwrap();
    check_case("bcbuild", bcbuild);

    if find_gcc().is_some() {
        let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
        let mut build = moro_bin();
        build.arg("build").arg(&path).arg("-o").arg(&exe);
        with_gcc_path(&mut build);
        let build_out = build.output().unwrap();
        check_case("build", build_out);
    } else {
        eprintln!("parity {name}: skipping build (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_compile_type_mismatch() {
    assert_compile_error_parity("type_mismatch", r#"
fn main() {
    let x: i32 = "hello";
    print(x);
}
"#, "type mismatch");
}

#[test]
fn parity_compile_use_of_moved_value() {
    assert_compile_error_parity("moved", r#"
fn main() {
    let s = "hi";
    let t = s;
    print(s);
}
"#, "moved");
}

#[test]
fn parity_compile_non_exhaustive_match() {
    assert_compile_error_parity("non_exhaustive", r#"
fn main() {
    let o: Option[i32] = Some(1);
    match o {
        Some(v) => { print(v); }
    }
}
"#, "exhaustive");
}

#[test]
fn parity_compile_immutable_assign() {
    assert_compile_error_parity("immutable_assign", r#"
fn main() {
    let x = 1;
    x = 2;
    print(x);
}
"#, "immutable");
}

#[test]
fn parity_unwrap_expect() {
    assert_parity("unwrap_expect", r#"
fn main() {
    let a: Option[i32] = Some(5);
    let b: Result[i32, string] = Ok(9);
    print(unwrap(a));
    print(unwrap(b));
    let c: Option[i32] = Some(7);
    print(expect(c, "nope"));
    let r: Result[i32, string] = Ok(3);
    print(expect(r, "bad"));
}
"#);
}

#[test]
fn parity_runtime_unwrap_none() {
    assert_runtime_error_parity("unwrap_none", r#"
fn main() {
    let a: Option[i32] = None;
    print(unwrap(a));
}
"#, "unwrap() called on none");
}

#[test]
fn parity_runtime_expect_none() {
    assert_runtime_error_parity("expect_none", r#"
fn main() {
    let a: Option[i32] = None;
    print(expect(a, "boom"));
}
"#, "expect(): boom");
}

#[test]
fn parity_runtime_unwrap_err() {
    assert_runtime_error_parity("unwrap_err", r#"
fn main() {
    let r: Result[i32, string] = Err("bad");
    print(unwrap(r));
}
"#, "unwrap() called on err");
}

#[test]
fn parity_string_interpolation() {
    assert_parity("string_interpolation", r#"
fn main() {
    let name = "Moro";
    let x = 2;
    let ok = true;
    print(f"hello {name}!");
    print(f"{x} + {x} = {x + x}");
    print(f"ok={ok}");
    print(f"{{escaped}}");
}
"#);
}

#[test]
fn parity_compile_interpolation_unsupported_type() {
    assert_compile_error_parity("interp_unsupported", r#"
fn main() {
    let a: [i32] = [1, 2];
    print(f"{a}");
}
"#, "string interpolation only supports");
}

#[test]
fn parity_file_io() {
    let dir = temp_dir("file_io");
    let file_path = dir.join("io.txt").to_string_lossy().replace('\\', "/");
    let missing_path = dir.join("missing.txt").to_string_lossy().replace('\\', "/");
    let main = format!(r#"
fn main() {{
    let p = "{file_path}";
    let w = write_file(clone(p), "hello");
    print(is_ok(w));
    print(file_exists(clone(p)));
    let r = read_file(clone(p));
    match r {{
        Ok(s) => {{ print(s); }}
        Err(e) => {{ print(e); }}
    }}
    let m = "{missing_path}";
    print(file_exists(clone(m)));
    let bad = read_file(clone(m));
    match bad {{
        Ok(s) => {{ print(s); }}
        Err(_) => {{ print(true); }}
    }}
}}
"#, file_path = file_path, missing_path = missing_path);
    // We can't use assert_parity because it overwrites main.moro in its own dir; run manually.
    let interp = run_interp(&dir, &main).unwrap_or_else(|e| panic!("file_io run: {e}"));
    let bcrun = run_bcrun(&dir, &main).unwrap_or_else(|e| panic!("file_io bcrun: {e}"));
    assert_eq!(interp, bcrun, "file_io: run vs bcrun");
    let bcfile = run_bcbuild_file(&dir, &main).unwrap_or_else(|e| panic!("file_io bcfile: {e}"));
    assert_eq!(interp, bcfile, "file_io: run vs bcfile");
    if find_gcc().is_some() {
        let exe = run_build_exe(&dir, &main).unwrap_or_else(|e| panic!("file_io exe: {e}"));
        assert_eq!(interp, exe, "file_io: run vs exe");
    } else {
        eprintln!("parity file_io: skipping build+exe (gcc not found)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_for_loop() {
    assert_parity("for_loop", r#"
fn main() {
    let mut sum = 0;
    let arr = [10, 20, 30, 40];
    for x in arr {
        if x == 20 { continue; }
        if x == 40 { break; }
        sum = sum + x;
    }
    print(sum);
    print(len(arr));

    let mut s = 0;
    for i in [1, 2, 3] {
        s = s + i;
    }
    print(s);
}
"#);
}


#[test]
fn parity_mod_and_bool_ops() {
    assert_parity("parity_mod_and_bool_ops", r#"
fn main() {
    print(10 % 3);
    print(7 % 2);
    print(true && false);
    print(true || false);
    print(false && (1 / 0 == 0));
    print(true || (1 / 0 == 0));
    print((1 < 2) && (3 >= 3));
    print((1 > 2) || (2 == 2));
}
"#);
}

#[test]
fn parity_comments() {
    assert_parity("comments", r#"
fn main() {
    // line comment
    let x = 10; /* block */ let y = 2;
    /* multi
       line */
    print(x % y); // 0
    print(x + y);
}
"#);
}

#[test]
fn parity_to_string() {
    assert_parity("to_string", r#"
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
}

#[test]
fn parity_compile_to_string_unsupported() {
    assert_compile_error_parity("to_string_unsupported", r#"
fn main() {
    let arr = [1, 2, 3];
    print(to_string(arr));
}
"#, "to_string() only supports");
}

#[test]
fn parity_ok_or() {
    assert_parity("ok_or", r#"
fn main() {
    let a: Option[i32] = Some(5);
    let b: Option[i32] = None;
    let r1: Result[i32, string] = ok_or(a, "missing");
    let r2: Result[i32, string] = ok_or(b, "missing");
    let v = match r1 { Ok(x) => x, Err(_) => 0 };
    let e = match r2 { Ok(_) => "ok", Err(msg) => msg };
    print(v);
    print(e);
}
"#);
}

#[test]
fn parity_eq_ordering() {
    assert_parity("eq_ordering", r#"
struct P { x: i32, y: i32 }
fn main() {
    let a = [1, 2, 3];
    let b = [1, 2, 3];
    let c = [1, 2, 4];
    print(clone(a) == clone(b));
    print(clone(a) == c);

    let p1 = P { x: 1, y: 2 };
    let p2 = P { x: 1, y: 2 };
    let p3 = P { x: 2, y: 1 };
    print(clone(p1) == clone(p2));
    print(clone(p1) == p3);

    let o1: Option[i32] = Some(7);
    let o2: Option[i32] = Some(7);
    let o3: Option[i32] = None;
    print(clone(o1) == clone(o2));
    print(o1 == o3);

    let s1 = "abc";
    let s2 = "abd";
    print(clone(s1) < s2);
    print(s1 == "abc");
}
"#);
}

#[test]
fn parity_index_assign_field_target() {
    assert_parity("index_assign_field", r#"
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
}

#[test]
fn parity_push_pop_field_target() {
    assert_parity("push_pop_field", r#"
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
}

#[test]
fn parity_push_pop_nested_field_target() {
    assert_parity("push_pop_nested_field", r#"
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
}

#[test]
fn parity_nested_field_assign() {
    assert_parity("nested_field_assign", r#"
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
}

#[test]
fn parity_complex_lvalues() {
    assert_parity("complex_lvalues", r#"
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
}
#[test]
fn parity_cli_args_env() {
    assert_parity("cli_args_env", r#"
fn main() {
    let a = args();
    print(len(a));
    let g = env_get("MORO_TEST_DOES_NOT_EXIST_XYZ_999");
    match g { Some(_) => { print("bad"); } None => { print("none"); } }
}
"#);
}

#[test]
fn parity_string_builtins() {
    assert_parity("string_builtins", r#"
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
}


#[test]
fn parity_string_more_builtins() {
    assert_parity("string_more_builtins", r#"
fn main() {
    let s = "hello";
    let c = char_at(s, 1);
    let bad = char_at(s, 99);
    match c { Some(v) => { print(v); } None => { print("none"); } }
    match bad { Some(v) => { print(v); } None => { print("none"); } }
    print(index_of("hello", "ll"));
    print(index_of("hello", "zz"));
    let n = parse_int("42");
    let e = parse_int("x");
    match n { Ok(v) => { print(v); } Err(_) => { print("err"); } }
    match e { Ok(_) => { print("bad"); } Err(_) => { print("err"); } }
}
"#);
}

#[test]
fn parity_compound_assignment() {
    assert_parity("compound_assignment", r#"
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
}

#[test]
fn parity_for_range() {
    assert_parity("for_range", r#"
fn main() {
    let mut sum: i32 = 0;
    for i in 0..5 {
        sum += i;
    }
    print(sum);

    let mut c: i32 = 0;
    for i in 0..10 {
        if i == 3 { continue; }
        if i == 7 { break; }
        c += 1;
    }
    print(c);
}
"#);
}

#[test]
fn parity_assert_builtin() {
    assert_parity("assert_builtin", r#"
fn main() {
    assert(true);
    assert(2 * 3 == 6, "math");
    let mut x: i32 = 0;
    for i in 0..3 { x += i; }
    assert(x == 3);
    print(x);
}
"#);
}

#[test]
fn parity_index_eval_order() {
    assert_parity("index_eval_order", r#"
fn t() -> string { print("T"); return "abc"; }
fn i() -> i64 { print("I"); return 1; }
fn main() {
    print(t()[i()]);
}
"#);
}

#[test]
fn parity_interp_parts_order() {
    assert_parity("interp_parts_order", r#"
fn m1() -> string { print("1"); return "a"; }
fn m2() -> string { print("2"); return "b"; }
fn main() {
    print(f"${m1()}${m2()}");
}
"#);
}

#[test]
fn parity_field_assign_eval_order() {
    assert_parity("field_assign_eval_order", r#"
struct C { v: i64 }
fn idx() -> i64 { print("I"); return 0; }
fn val() -> i64 { print("V"); return 9; }
fn main() {
    let mut cs: [C] = [C { v: 1 }];
    cs[idx()].v = val();
    print(cs[0].v);
}
"#);
}

#[test]
fn parity_nested_index_assign_eval_order() {
    assert_parity("nested_index_assign_eval_order", r#"
fn i1() -> i64 { print("I1"); return 0; }
fn i2() -> i64 { print("I2"); return 1; }
fn v() -> i64 { print("V"); return 9; }
fn main() {
    let mut a: [[i64]] = [[1, 2], [3, 4]];
    a[i1()][i2()] = v();
    print(a[0][1]);
}
"#);
}

#[test]
fn parity_push_place_eval_order() {
    assert_parity("push_place_eval_order", r#"
fn i1() -> i64 { print("I1"); return 0; }
fn i2() -> i64 { print("I2"); return 1; }
fn v() -> i64 { print("V"); return 9; }
fn main() {
    let mut a: [[[i64]]] = [[[1, 2], [3, 4]]];
    push(a[i1()][i2()], v());
    print(a);
}
"#);
}

#[test]
fn parity_push_method_eval_order() {
    assert_parity("push_method_eval_order", r#"
fn i1() -> i64 { print("I1"); return 0; }
fn i2() -> i64 { print("I2"); return 1; }
fn v() -> i64 { print("V"); return 9; }
fn main() {
    let mut a: [[[i64]]] = [[[1, 2], [3, 4]]];
    a[i1()][i2()].push(v());
    print(a);
}
"#);
}

#[test]
fn parity_map_insert_eval_order() {
    assert_parity("map_insert_eval_order", r#"
fn k2() -> string { print("K2"); return "b"; }
fn v() -> i64 { print("V"); return 9; }
fn idx() -> i64 { print("I"); return 0; }
fn main() {
    let mut ms: [Map[string, i64]] = [map_new()];
    map_insert(ms[idx()], k2(), v());
    print(map_contains(ms[0], "b"));
    print(map_get(ms[0], "b"));
}
"#);
}

#[test]
fn parity_clone_method_containers() {
    assert_parity("clone_method_containers", r#"
struct C { v: i64 }
fn main() {
    let s: string = "abc";
    print(s.clone());
    print(s);
    let a: [i64] = [1, 2];
    print(a.clone());
    print(a);
    let c: C = C { v: 5 };
    print(c.clone().v);
    print(c.v);
}
"#);
}

#[test]
fn parity_range_inclusive_abs_min_max() {
    assert_parity("range_inclusive_abs_min_max", r#"
fn main() {
    let mut s: i32 = 0;
    for i in 1..=5 { s += i; }
    print(s);
    print(abs(-7));
    print(min(3, 9));
    print(max(3, 9));
}
"#);
}

#[test]
fn parity_clamp_sign_pow() {
    assert_parity("clamp_sign_pow", r#"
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
}

#[test]
fn parity_beta3_class_arrays() {
    assert_parity("beta3_class_arrays", r#"
class Item {
    name: string,
    count: i32,
    fn new(n: string, c: i32) -> Item { return Item { name: n, count: c }; }
    fn add_one(mut self) -> Item { self.count = self.count + 1; return self; }
    fn label(self) -> string { return f"Item {self.name} x{self.count}"; }
}
fn main() {
    let mut it = Item.new("box", 2);
    it = it.add_one();
    print(it.label());
    print(it.name);
    let mut items: [i32] = [10, 20, 30];
    push(items, 40);
    for item in items { print(item); }
    let v = pop(items);
    match v { Some(x) => { print(x); } None => { print(-1); } }
    let name = "Moro";
    print(f"Hello {name}");
}
"#);
}


#[test]
fn parity_builtin_shadowing() {
    assert_parity("builtin_shadowing", r#"
fn len(x: i32) -> i32 { return x + 1; }
fn main() { print(len(5)); }
"#);
}

#[test]
fn parity_negative_index() {
    assert_parity("negative_index", r#"
fn main() {
    let mut a: [i32] = [10, 20, 30];
    print(a[-1]);
    print(a[-3]);
    a[-1] = 99;
    print(a[2]);
}
"#);
}

#[test]
fn parity_beta6_floats() {
    assert_parity("beta6_floats", r#"
fn main() {
    print(3.14);
    print(1.0 / 3.0);
    print(0.1 + 0.2);
    print(2.5 * 4.0);
    print(1 + 2.5);
    print(abs(-2.5));
    print(min(1.5, 2.5));
    print(clamp(5.0, 1.0, 3.0));
    print(sign(-2.5));
}
"#);
}

#[test]
fn parity_beta6_try() {
    assert_parity("beta6_try", r#"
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
fn main() {
    match calc() { Ok(v) => { print(v); } Err(e) => { print(e); } }
    match get_first() { Some(v) => { print(v); } None => { print(-1); } }
}
"#);
}

#[test]
fn parity_beta6_if_expr() {
    assert_parity("beta6_if_expr", r#"
fn main() {
    let x = if 3 > 2 { 10 } else { 20 };
    print(x);
    let y = if x < 5 { "small" } else if x < 15 { "mid" } else { "big" };
    print(y);
}
"#);
}

#[test]
fn parity_beta6_string_index() {
    assert_parity("beta6_string_index", r#"
fn main() {
    let s = "héllo";
    print(s[0]);
    print(s[1]);
    print(s[-1]);
}
"#);
}

#[test]
fn parity_beta6_dot_methods() {
    assert_parity("beta6_dot_methods", r#"
fn main() {
    let s = "  hi  ";
    print(s.trim());
    print(s.len());
    let parts = "a,b,c".split(",");
    print(parts[1]);
    let mut a: [i32] = [1, 2];
    a.push(3);
    print(a.len());
    print(a.pop());
}
"#);
}

#[test]
fn parity_beta6_shorthand() {
    assert_parity("beta6_shorthand", r#"
struct Point { x: i32, y: i32 }
fn main() {
    let x = 3;
    let y = 4;
    let p = Point { x, y };
    print(p.x + p.y);
}
"#);
}

#[test]
fn parity_beta6_float_ops() {
    assert_parity("beta6_float_ops", r#"
fn main() {
    let x: f64 = 3;
    print(x + 1);
    print(2 * 0.5);
    print(1.5 < 2);
    print(2.0 == 2);
    print(to_string(2.5));
}
"#);
}


#[test]
fn parity_beta7_bigint() {
    assert_parity("beta7_bigint", r##"
fn main() {
    print(9223372036854775807 + 1);
    print(5000000000);
}
"##);
}

#[test]
fn parity_beta7_float_inf() {
    assert_parity("beta7_float_inf", r##"
fn main() {
    print(1e999);
    print(-1e999);
    print(1e20);
}
"##);
}

#[test]
fn parity_beta7_split_empty() {
    assert_parity("beta7_split_empty", r##"
fn main() {
    let c = split("abc", "");
    print(len(c));
    print(c[1]);
    print(len(c[0]));
}
"##);
}

#[test]
fn parity_beta7_abs_min() {
    assert_parity("beta7_abs_min", r##"
fn main() {
    let m = -9223372036854775807 - 1;
    print(abs(m));
    print(-m);
}
"##);
}

#[test]
fn parity_beta7_bare_return() {
    assert_parity("beta7_bare_return", r##"
fn f() { return }
fn main() {
    f();
    print(1);
}
"##);
}


#[test]
fn parity_deep_recursion() {
    assert_parity("deep_recursion", r##"
fn sum(n: i64) -> i64 { if n <= 0 { return 0; } return n + sum(n - 1); }
fn main() { print(sum(20000)); }
"##);
}


#[test]
fn parity_beta7_lexer_loop() {
    assert_parity("beta7_lexer_loop", r##"
fn main() {
    let переменная = 0xFF;
    print(переменная);
    print(0b101);
    print(1_000);
    print("a\u{41}b");
    print(len("x\0y"));
    let mut i = 0;
    loop {
        i = i + 1;
        if i >= 3 { break; }
    }
    print(i);
}
"##);
}


#[test]
fn parity_beta7_string_repeat() {
    assert_parity("beta7_string_repeat", r##"
fn main() {
    print("ab" * 3);
    print(2 * "xy");
    print("x" * 0);
    let n: i64 = 2;
    print("z" * n);
}
"##);
}


#[test]
fn parity_beta7_streaming() {
    assert_parity("beta7_streaming", r##"
fn main() {
    print(fib(12));
    let b = Box { v: 7 };
    print(b.get());
    print(greet("moro"));
}
fn greet(s: string) -> string { return "hi " + s; }
fn fib(n: i32) -> i32 {
    if n <= 1 { return n; }
    return fib(n - 1) + fib(n - 2);
}
struct Box { v: i32 }
impl Box {
    fn get(self) -> i32 { return self.v; }
}
"##);
}


#[test]
fn parity_beta7_nul_cops() {
    assert_parity("beta7_nul_cops", r##"
fn main() {
    let a = " x\0y ";
    print(len(a.trim()));
    let b = "x\0y\0z";
    print(b.replace("\0", "Z"));
    let c = "a\0b";
    let p = c.split("\0");
    print(len(p));
    print(p[0]);
    print(p[1]);
    let d = "x\0y";
    let u = substring(d, 1, 1);
    print(u == "\0");
    let e = "x\0y";
    print(e.contains("\0"));
    let xs = ["a", "b"];
    print(len(join(xs, "\0")));
}
"##);
}


#[test]
fn parity_beta8_hashmap_sort_sqrt() {
    assert_parity("beta8_hashmap_sort_sqrt", r##"
fn main() {
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "a", 1);
    map_insert(m, "a", 2);
    print(unwrap(map_get(m, "a")));
    print(map_contains(m, "b"));
    let mut xs = [3, 1, 2];
    sort(xs);
    print(xs[0] * 10 + xs[2]);
    print(sqrt(16.0));
    let mut by_id: Map[i64, string] = map_new();
    map_insert(by_id, 7, "seven");
    print(unwrap(map_get(by_id, 7)));
}
"##);
}


#[test]
fn parity_rc_deep_sum_i64() {
    assert_parity("rc_deep_sum_i64", r##"
fn sum(n: i64) -> i64 {
    if n <= 0 { return 0; }
    return n + sum(n - 1);
}
fn main() {
    print(sum(70000));
}
"##);
}


#[test]
fn parity_rc2_sort_nan_last() {
    assert_parity("rc2_sort_nan_last", r##"
fn main() {
    let mut xs = [2.0, sqrt(-1.0), 1.0];
    sort(xs);
    print(xs[0]);
    print(xs[1]);
    print(xs[2]);
}
"##);
}


#[test]
fn parity_rc3_sort_negzero_stable() {
    assert_parity("rc3_sort_negzero_stable", r##"
fn main() {
    let mut xs = [0.0, -0.0, -1.0, 0.0];
    sort(xs);
    print(xs[0]);
    print(xs[1]);
    print(xs[2]);
    print(xs[3]);
}
"##);
}


#[test]
fn parity_rc4_pow_float_exp() {
    assert_parity("rc4_pow_float_exp", r##"
fn main() {
    print(pow(2, 62));
    print(0.0000001);
    print(max(1.0, sqrt(-1.0)));
    print(abs(-0.0));
}
"##);
}


#[test]
fn parity_rc5_container_strings_raw() {
    assert_parity("rc5_container_strings_raw", r##"
struct Bag { name: string, n: i64 }
fn main() {
    print(Some("seven"));
    print(["a", "b"]);
    let r: Result[string, string] = Ok("x");
    print(r);
    let e: Result[string, string] = Err("bad");
    print(e);
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "k1", 1);
    print(m);
    print(Bag { name: "hi", n: 3 });
    print([["a"], ["b"]]);
    print("plain");
    print(to_string("hi"));
}
"##);
}


#[test]
fn parity_rc6_literal_match() {
    assert_parity("rc6_literal_match", r##"
fn classify(n: i64) -> string {
    match n {
        1 => { return "one"; }
        -1 => { return "neg one"; }
        _ => { return "other"; }
    }
}
fn main() {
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
}
"##);
}


#[test]
fn parity_v12_user_enums() {
    assert_parity("v12_user_enums", r##"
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
"##);
}

#[test]
fn parity_v12_audit_order() {
    assert_parity("v12_audit_order", r##"
fn p1() -> i32 { print("one"); return 1; }
fn p2() -> i32 { print("two"); return 2; }
fn main() {
    print(p1() + p2());
    print(min(p2(), p1()));
    print("\u{a0}x\u{2003}".trim().len());
    match read_file("__missing_audit_8f3a9.moro") {
        Ok(c) => { print(c); }
        Err(e) => { print(e); }
    }
}
"##);
}

#[test]
fn parity_v13_polish() {
    assert_parity("v13_polish", r##"
enum Color { Red, Green, Blue }
struct Point { x: i64, y: i64 }
fn main() {
    print(match parse_float("1.5") { Ok(v) => v, Err(_) => 0.0 });
    print(is_empty(""));
    print(is_empty([1]));
    let mut m: Map[string, i64] = map_new();
    map_insert(m, "b", 2);
    map_insert(m, "a", 1);
    print(map_keys(m));
    print(map_values(m));
    let mut a = [1, 2, 3];
    reverse(a);
    print(a);
    let p = Point { x: 3, y: 4 };
    match p.clone() { Point { x, y } => { print(x + y); } }
    let c = Color::Blue;
    print(c.clone());
    match c { Color::Red => { print("red"); } _ => { print("other"); } }
}
"##);
}

#[test]
fn parity_v14_closures() {
    assert_parity("closures_lambda", r#"fn main() { let add = fn(x: i64, y: i64) -> i64 { return x + y; }; print(add(2, 3)); }"#);
    assert_parity("closures_snapshot", r#"fn main() { let mut n: i64 = 10; let f = fn(x: i64) -> i64 { return x + n; }; n = 99; print(f(1)); }"#);
    assert_parity("closures_named", r#"fn inc(x: i64) -> i64 { return x + 1; } fn main() { let g = inc; print(g(41)); }"#);
    assert_parity("closures_invoke", r#"fn main() { print((fn(x: i64) -> i64 { return x * 2; })(21)); }"#);
}

#[test]
fn parity_nested_place_builtins() {
    assert_parity("nested_place_builtins", r#"
fn main() {
    let mut a: [[i64]] = [[3, 1, 2]];
    sort(a[0]);
    print(a[0][0] * 100 + a[0][2]);
    reverse(a[0]);
    print(a[0][0] * 100 + a[0][2]);
    a[0].push(7);
    print(a[0][3]);
}
"#);
}

#[test]
fn parity_trait_impl() {
    assert_parity("trait_impl", r#"
trait Shape { fn area(self) -> i64; fn name(self) -> string; }
struct Sq { s: i64 }
struct Rc { w: i64, h: i64 }
impl Shape for Sq {
    fn area(self) -> i64 { return self.s * self.s; }
    fn name(self) -> string { return "sq"; }
}
impl Shape for Rc {
    fn area(self) -> i64 { return self.w * self.h; }
    fn name(self) -> string { return "rc"; }
}
fn total_area(q: Sq, r: Rc) -> i64 { return q.area() + r.area(); }
fn main() {
    let q = Sq { s: 5 };
    let r = Rc { w: 3, h: 4 };
    print(q.area());
    print(r.area());
    print(q.name());
    print(total_area(q, r));
}
"#);
}

#[test]
fn parity_trait_generic_impl() {
    assert_parity("trait_generic_impl", r#"
trait Box<T> { fn get(self) -> T; }
struct Sq { s: i64 }
impl Box<i64> for Sq { fn get(self) -> i64 { return self.s; } }
fn main() {
    let q = Sq { s: 5 };
    print(q.get());
}
"#);
}

#[test]
fn parity_trait_generic_composite_arg() {
    assert_parity("trait_generic_composite_arg", r#"
trait Box<T> { fn get(self) -> T; }
struct Sq { s: [i64] }
impl Box<[i64]> for Sq { fn get(self) -> [i64] { return self.s; } }
fn main() {
    let q = Sq { s: [1, 2, 3] };
    print(q.get());
}
"#);
    assert_parity("trait_generic_composite_arg2", r#"
trait Box<T> { fn get(self) -> T; }
struct Sq { s: i64 }
impl Box<Option[i64]> for Sq { fn get(self) -> Option[i64] { return Some(self.s); } }
fn main() {
    let q = Sq { s: 5 };
    print(q.get());
}
"#);
}

#[test]
fn parity_module_private_opaque() {
    assert_parity_module(
        "module_private_opaque",
        "lib.moro",
        r#"
struct Secret { x: i64 }
pub fn make_secret() -> Secret { return Secret { x: 42 }; }
pub fn reveal(s: Secret) -> i64 { return s.x; }
"#,
        r#"
import "lib.moro" as lib;
fn main() {
    let s = lib.make_secret();
    print(lib.reveal(s));
}
"#,
    );
}

#[test]
fn parity_module_private_rejected() {
    let dir = temp_dir("module_private_rejected");
    std::fs::write(dir.join("lib.moro"), "fn hidden() -> i64 { return 7; }\npub fn shown() -> i64 { return 8; }\nstruct Secret { x: i64 }\npub struct Open { x: i64 }\n").unwrap();
    let cases = [
        ("import \"lib.moro\" as lib;\nfn main() { print(lib.hidden()); }\n", "undefined function 'lib::hidden'"),
        ("import \"lib.moro\" as lib;\nfn main() { let s = lib.Secret { x: 1 }; print(s.x); }\n", "unknown struct 'lib::Secret'"),
    ];
    for (src, needle) in cases {
        let main = dir.join("main.moro");
        std::fs::write(&main, src).unwrap();
        for mode in ["run", "bcrun", "build"] {
            let out = moro_bin().arg(mode).arg(&main).output().unwrap();
            assert!(!out.status.success(), "private access via {mode} must fail: {}", src);
            let err = normalize(&out.stderr);
            assert!(err.contains(needle), "{mode} stderr should contain {needle:?}: {err}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_import_cycle_rejected() {
    let dir = temp_dir("import_cycle_rejected");
    std::fs::write(dir.join("aa.moro"), "import \"bb.moro\" as bb;\npub fn fa() -> i64 { return 1; }\n").unwrap();
    std::fs::write(dir.join("bb.moro"), "import \"aa.moro\" as aa;\npub fn fb() -> i64 { return 2; }\n").unwrap();
    let main = dir.join("main.moro");
    std::fs::write(&main, "import \"aa.moro\" as aa;\nimport \"bb.moro\" as bb;\nfn main() { print(aa.fa() + bb.fb()); }\n").unwrap();
    for mode in ["run", "bcrun", "build"] {
        let out = moro_bin().arg(mode).arg(&main).output().unwrap();
        assert!(!out.status.success(), "import cycle via {mode} must fail");
        let err = normalize(&out.stderr);
        assert!(err.contains("cyclic import"), "{mode} stderr should mention cyclic import: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_inheritance_multiple_bases_override() {
    assert_parity(
        "inheritance",
        r#"
class A {
    x: i64
    fn get_x(self) -> i64 { return self.x; }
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
    let d = D { x: 2, y: 3, z: 4 };
    print(d.get_x());
    print(d.get_y());
    print(d.val());
    print(d.z);
}
"#,
    );
}

#[test]
fn parity_inheritance_module() {
    assert_parity_module(
        "inheritance_module",
        "inheritlib.moro",
        r#"
pub class A {
    x: i64
    pub fn get_x(self) -> i64 { return self.x; }
}
pub class B(A) {
    y: i64
    pub fn get_y(self) -> i64 { return self.y; }
}
pub fn make() -> B { return B { x: 11, y: 31 }; }
pub fn run_inside() -> i64 {
    let b = B { x: 5, y: 6 };
    return b.get_x() * 10 + b.get_y();
}
"#,
        r#"
import "inheritlib.moro" as lib;
fn main() {
    let b = lib.make();
    print(b.get_x());
    print(b.get_y());
    print(lib.run_inside());
}
"#,
    );
}

#[test]
fn parity_bc_binary_format() {
    let dir = temp_dir("bc_binary");
    let main = dir.join("main.moro");
    std::fs::write(&main, "fn main() { print(6 * 7); print(1.5 + 2.25); print(\"hi\"); }\n").unwrap();
    let bc = dir.join("main.morobc");
    let built = moro_bin().arg("bcbuild").arg(&main).arg("-o").arg(&bc).output().unwrap();
    assert!(built.status.success(), "bcbuild: {}", normalize(&built.stderr));
    let bytes = std::fs::read(&bc).unwrap();
    assert!(bytes.starts_with(b"MOROBC"), "binary magic missing: {:?}", &bytes[..bytes.len().min(16)]);
    assert_eq!(u32::from_le_bytes(bytes[6..10].try_into().unwrap()), 11, "BC version in header");
    let run = moro_bin().arg("bcrun").arg(&bc).output().unwrap();
    assert!(run.status.success(), "bcrun binary: {}", normalize(&run.stderr));
    assert_eq!(normalize(&run.stdout), "42\n3.75\nhi");
    // Old JSON format with a stale version is rejected cleanly.
    let old = dir.join("old.morobc");
    std::fs::write(&old, r#"{"version":10,"program":{"functions":{}}}"#).unwrap();
    let run = moro_bin().arg("bcrun").arg(&old).output().unwrap();
    assert!(!run.status.success());
    assert!(normalize(&run.stderr).contains("unsupported bytecode version 10 (expected 11)"), "{}", normalize(&run.stderr));
    // Truncated binary is a clean deserialize error, not a panic.
    let trunc = dir.join("trunc.morobc");
    std::fs::write(&trunc, &bytes[..16]).unwrap();
    let run = moro_bin().arg("bcrun").arg(&trunc).output().unwrap();
    assert!(!run.status.success());
    assert!(normalize(&run.stderr).contains("failed to deserialize bytecode"), "{}", normalize(&run.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}
