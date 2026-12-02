# Moro Language Spec (Draft)

> Draft specification for the current MVP. This document describes implemented behavior and near-term intent; it is not a production-stability guarantee.

## 1. Principles

- **Safety first**: safe memory behavior by default.
- **Explicit over magic**: mutability and types are explicit where needed.
- **Simple syntax**: readable and small.
- **No footguns by default**: no `null`, no `unsafe`, no manual memory management in safe code.

## 2. Memory Model (MVP)

Moro uses a practical ownership/move model inspired by Rust, but simpler:

- **Ownership**: values have clear ownership.
- **Move semantics**: non-copy values (`string`, `[T]`, `struct/class`, non-copy `Option/Result`) move.
- **Copy types**: scalar values like `i32`, `i64`, `bool` are copy. `Option/Result` are copy when inner types are copy.
- **Mutability**: `let` is immutable, `let mut` is mutable.
- **No GC as core model**: runtime manages values deterministically (interpreter/VM use host/runtime management; C backend uses RC heap objects).
- **No manual free / no null**.

### Current safety checks

- Conservative static move/use-after-move checks
- Runtime bounds checks for array indexing
- Runtime diagnostics for invalid operations (division by zero, unwrap/expect failures, etc.)

### Not implemented yet

- Full Rust-style borrow checker
- References/lifetimes (`&T`, `&mut T`)
- Unsafe code

## 3. Syntax

### 3.1 Functions

```moro
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() {
    print(add(2, 3));
}
```

### 3.2 Variables

```moro
let x: i32 = 10;
let mut y = 20;
y = y + 1;
```

### 3.3 Types

Implemented MVP types:

- `i32`, `i64`, `bool`, `string`
- Arrays: `[T]`
- Structs: `struct Name { field: Type, ... }`
- Classes/impl methods: `class`, `impl`
- `Option[T]`, `Result[T, E]`
- Qualified module types: `math.Point`

### 3.4 Structs, Classes, Impl

```moro
struct Point { x: i32, y: i32 }

class Counter {
    value: i32,
    fn new(v: i32) -> Counter { return Counter { value: v }; }
    fn inc(mut self) -> Counter { self.value = self.value + 1; return self; }
}
```

MVP method model is **self v1**: mutating methods take `mut self` and return updated `Self`; call sites reassign: `c = c.inc();`

### 3.5 Control Flow

```moro
if x > 0 { print("pos"); } else { print("neg"); }

while y > 0 {
    y = y - 1;
    break;
    continue;
}

match opt {
    Some(v) => { print(v); }
    None => { print(0); }
}

let value = match opt {
    Some(v) => v + 1,
    None => 0,
};
```

- `match` statement supports block arms.
- `match` expression supports expression arms.
- `Option` matches must be exhaustive (`Some`+`None` or `_`); `Result` (`Ok`+`Err` or `_`).

### 3.6 Option/Result

```moro
let a: Option[i32] = Some(5);
let b: Option[i32] = None;
let r: Result[i32, string] = Ok(1);
let e: Result[i32, string] = Err("fail");
```

Helpers: `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `unwrap`, `expect`.

### 3.7 Modules

```moro
import "math.moro" as math;

fn main() {
    print(math.add(1, 2));
    let p = math.Point { x: 1, y: 2 };
}
```

- File-based imports with alias.
- `pub` controls module API visibility.
- Qualified calls/types: `alias.fn(...)`, `alias.Type { ... }`.

### 3.8 Builtins

`print`, `len`, `clone`, `push`, `pop`, `Some`, `None`, `Ok`, `Err`, `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `unwrap`, `expect`.

Notes:
- `print/len/clone/is_*` use peek semantics (do not move source ident/field/index in normal use).
- `push/pop` require a mutable identifier array as first argument (MVP limitation).
- `pop` returns `Option[T]`.

## 4. Execution Modes

- `moro run` — AST interpreter
- `moro check` — parse + typecheck
- `moro bcrun` — bytecode VM (in-memory compile or `.morobc`)
- `moro bcbuild` — emit `.morobc` (versioned JSON envelope, `BC_VERSION=1`)
- `moro build` — native executable via C codegen + `gcc`

Parity tests cover behavior across runtimes where applicable.

## 5. Diagnostics

Errors should include kind and message; many include source span (`file:line:col`). Runtime/compile error formats may vary slightly by backend, but parity tests enforce key semantics.

## 6. Known Limitations / Future Work

- Borrow checker/references/lifetimes
- User-defined enums, generics, traits, inheritance
- General lvalue mutation for `push/pop` and richer field/index targets
- Richer module system (packages, visibility edge cases, collisions)
- Compact binary bytecode format
- Standard library, I/O, FFI, tooling
