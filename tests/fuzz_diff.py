#!/usr/bin/env python3
"""Differential fuzzer for Moro Lang: generate small well-typed programs,
run them in all three modes (interpreter `run`, bytecode `bcbuild`+`bcrun`,
compiled C via `build` + exe) and compare rc/stdout/stderr-core.

Usage:
    python tests/fuzz_diff.py [--seed N] [--cases N]

Deterministic for a given seed. Exits 1 on the first divergence class found
(all cases are still run and reported). Standalone script; not a cargo test.
"""

import argparse
import random
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def find_moro() -> Path:
    root = Path(__file__).resolve().parent.parent
    name = "moro.exe" if sys.platform.startswith("win") else "moro"
    for cand in (root / "target" / "debug" / name, root / "target" / "release" / name):
        if cand.exists():
            return cand
    raise SystemExit("moro binary not found; run `cargo build` first")


def asc(x) -> str:
    if isinstance(x, bytes):
        return x.decode("utf-8", "backslashreplace").encode("ascii", "backslashreplace").decode("ascii")
    return str(x).encode("ascii", "backslashreplace").decode("ascii")


def norm_stderr(text: str) -> str:
    text = text.replace("\r\n", "\n")
    out = []
    for line in text.splitlines():
        if "panicked at" in line or line.startswith("thread '"):
            continue
        line = re.sub(r"^.*?:\d+:\d+:\s*", "", line)
        out.append(line)
    return "\n".join(out).strip()


def norm_stdout(text: str) -> str:
    return text.replace("\r\n", "\n")


def run_cmd(cmd, timeout=20):
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    return p.returncode, norm_stdout(p.stdout), norm_stderr(p.stderr)


WORDS = ["alpha", "beta", "gamma", "delta", "moro", "lang", "x1", "yy", "zzz", "k-9"]


def gen_case(rng: random.Random) -> str:
    kind = rng.randrange(10)
    a, b, c = rng.randint(-20, 20), rng.randint(1, 9), rng.randint(-100, 100)
    if kind == 0:  # integer arithmetic
        return f"""fn main() {{
    let a: i64 = {a};
    let b: i64 = {b};
    print(a + b * 3 - {c});
    print(a / b);
    print(a % b);
    print(a * a - b);
}}
"""
    if kind == 1:  # floats (simple exact prints)
        x = rng.randint(0, 20)
        return f"""fn main() {{
    let f: f64 = {x}.5;
    print(f + 1.5);
    print(f * 2.0);
    print(parse_float("2.25"));
    print(parse_float("nope"));
    print("3.5".parse_float());
}}
"""
    if kind == 2:  # strings
        w = rng.choice(WORDS)
        return f"""fn main() {{
    let s = "{w} world";
    print(s.len());
    print(s.contains("world"));
    print(s.substring(0, {len(w)}));
    print(s.char_at(0));
    print(is_empty(""));
    print(s.is_empty());
    print(parse_int("42"));
    print("7x".parse_int());
}}
"""
    if kind == 3:  # arrays: push/pop/sort/reverse/index
        xs = [rng.randint(-9, 9) for _ in range(4)]
        lit = "[" + ", ".join(str(v) for v in xs) + "]"
        return f"""fn main() {{
    let mut a: [i64] = {lit};
    a.push({c});
    print(a.pop());
    sort(a);
    print(a);
    reverse(a);
    print(a);
    a.reverse();
    print(a);
    print(a.len());
    print(is_empty(a));
    print(a[-1]);
}}
"""
    if kind == 4:  # map: insert/get/keys/values order
        ks = rng.sample(WORDS, 3)
        entries = "\n".join(f'    map_insert(m, "{k}", {rng.randint(0, 99)});' for k in ks)
        return f"""fn main() {{
    let mut m: Map[string, i64] = map_new();
{entries}
    print(map_keys(m));
    print(map_values(m));
    print(m.keys());
    print(m.len());
    print(is_empty(m));
    print(map_get(m, "{ks[0]}"));
    print(map_get(m, "missing"));
}}
"""
    if kind == 5:  # enums + match (stmt + expr + equality + clone)
        return f"""enum Color {{ Red, Green(i64), Blue }}
fn main() {{
    let c1 = Color::Red;
    let c2 = Color::Green({c});
    print(c1);
    print(c2);
    print(c1 == Color::Red);
    print(c1.clone());
    match c2 {{
        Color::Green(v) => {{ print(v + 1); }}
        Color::Red => {{ print(0); }}
        Color::Blue => {{ print(9); }}
    }}
    let n: i64 = match Color::Blue {{ Color::Red => 1, Color::Green(_) => 2, Color::Blue => 3 }};
    print(n);
}}
"""
    if kind == 6:  # struct patterns
        return f"""struct Point {{ x: i64, y: i64 }}
struct Wrap {{ p: Point }}
fn main() {{
    let p = Point {{ x: {a}, y: {b} }};
    match p.clone() {{
        Point {{ x, y }} => {{ print(x + y); }}
    }}
    match p.clone() {{
        Point {{ x: 0, .. }} => {{ print(100); }}
        Point {{ x, .. }} => {{ print(x); }}
    }}
    match p.clone() {{
        Point {{ }} => {{ print(7); }}
    }}
    let v: i64 = match p {{ Point {{ x, .. }} => x, _ => 0 }};
    print(v);
    match Wrap {{ p: Point {{ x: {a}, y: 2 }} }} {{
        Wrap {{ p: Point {{ x, .. }} }} => {{ print(x); }}
        _ => {{ print(0); }}
    }}
}}
"""
    if kind == 7:  # enum impl + dot clone + static
        return f"""enum Color {{ Red, Green, Blue }}
impl Color {{
    fn code(self) -> i64 {{
        match self {{
            Color::Red => {{ return 1; }}
            Color::Green => {{ return 2; }}
            Color::Blue => {{ return 3; }}
        }}
    }}
    fn red() -> Color {{ return Color::Red; }}
}}
fn main() {{
    let c = Color::Blue;
    print(c.code());
    print(c.clone().code());
    print(Color.red().code());
}}
"""
    if kind == 8:  # recursive enum list + functions
        return f"""enum IntList {{ Nil, Cons(i64, IntList) }}
fn sum(xs: IntList) -> i64 {{
    match xs {{
        IntList::Nil => {{ return 0; }}
        IntList::Cons(h, t) => {{ return h + sum(t); }}
    }}
}}
fn dbl(x: i64) -> i64 {{ return x * 2; }}
fn main() {{
    print(sum(IntList::Cons({a}, IntList::Cons({b}, IntList::Cons({c}, IntList::Nil)))));
    print(dbl({a}) + dbl({b}));
}}
"""
    # runtime-error parity: integer division by zero
    return f"""fn boom(x: i64) -> i64 {{ return {a} / x; }}
fn main() {{
    print(boom(0));
}}
"""


def run_three(moro: Path, src: Path, work: Path):
    results = []
    # interpreter
    try:
        results.append(("run", run_cmd([str(moro), "run", str(src)])))
    except subprocess.TimeoutExpired:
        results.append(("run", ("timeout", "", "")))
    # bytecode
    bc = work / "prog.morobc"
    try:
        rc, _o, e = run_cmd([str(moro), "bcbuild", str(src), "-o", str(bc)])
        if rc != 0:
            results.append(("bcrun", (rc, "", e)))
        else:
            results.append(("bcrun", run_cmd([str(moro), "bcrun", str(bc)])))
    except subprocess.TimeoutExpired:
        results.append(("bcrun", ("timeout", "", "")))
    # compiled C
    exe = work / ("prog.exe" if sys.platform.startswith("win") else "prog")
    try:
        rc, _o, e = run_cmd([str(moro), "build", str(src), "-o", str(exe)])
        if rc != 0:
            results.append(("cex", (rc, "", e)))
        else:
            results.append(("cex", run_cmd([str(exe)])))
    except subprocess.TimeoutExpired:
        results.append(("cex", ("timeout", "", "")))
    return results


def main() -> int:
    ap = argparse.ArgumentParser(description="Moro differential fuzzer (run/bcrun/C)")
    ap.add_argument("--seed", type=int, default=12648430)
    ap.add_argument("--cases", type=int, default=80)
    args = ap.parse_args()

    moro = find_moro()
    rng = random.Random(args.seed)
    diffs = 0
    for i in range(args.cases):
        src_text = gen_case(rng)
        with tempfile.TemporaryDirectory(prefix="moro_fuzz_") as td:
            work = Path(td)
            src = work / "t.moro"
            src.write_text(src_text, encoding="utf-8")
            results = run_three(moro, src, work)
        sigs = [r for _name, r in results]
        if not (sigs[0] == sigs[1] == sigs[2]):
            diffs += 1
            print(f"DIFF case {i} (seed={args.seed})")
            print("--- source ---")
            print(asc(src_text))
            for name, sig in results:
                print(f"[{name}] rc={sig[0]} stdout={asc(repr(sig[1]))} stderr={asc(repr(sig[2]))}")
            print("--------------")
    print(f"TOTAL {args.cases} DIFFS {diffs}")
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
