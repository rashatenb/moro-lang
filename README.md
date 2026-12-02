# Moro

Moro is a small, experimental programming language focused on **simple syntax** and **practical memory safety**.  
Source files use the `.moro` extension.

> Status: **MVP / prototype**. Moro is usable for experiments and learning, but it is not production-ready.

## Highlights

- **Memory-safety MVP**: no `null`, no `unsafe`, no manual memory management
- **Move semantics** for non-copy values (`string`, `[T]`, structs, non-copy `Option/Result`)
- **Explicit mutability**: `let` by default, `let mut` for mutation
- **Option/Result + match**: `Some/None/Ok/Err`, exhaustive `match`, expression and statement forms
- **Three execution modes**:
  - `moro run` — AST interpreter
  - `moro bcrun` — bytecode VM (no gcc)
  - `moro build` — native `.exe` via C codegen + `gcc`

## Install / Build

Moro is implemented in Rust.

```bash
# from the repository root
cargo build --release

# run the CLI through cargo
cargo run -- --help
```

The compiled binary will be at `target/release/moro` (or `moro.exe` on Windows).

## CLI

```bash
moro run <file.moro>                # Run with interpreter
moro check <file.moro>              # Parse + typecheck
moro build <file.moro> [-o out]     # Build native exe via C + gcc
moro bcrun <file.moro|file.morobc>  # Run bytecode VM (no gcc)
moro bcbuild <file.moro> [-o out]   # Compile to .morobc bytecode
moro --help
moro --version
```

> `moro build` requires `gcc` in `PATH` (MinGW on Windows works).

## Quick Example

```moro
fn main() {
    print("Hello from Moro!");
    let x: i32 = 2;
    let y: i32 = 3;
    print(x + y);
}
```

Run it:

```bash
cargo run -- run examples/hello.moro
cargo run -- bcrun examples/hello.moro
cargo run -- build examples/hello.moro -o hello.exe
```

## Language Overview

### Types

- Scalars: `i32`, `i64`, `bool`, `string`
- Arrays: `[T]`
- Structs/classes: `struct`, `class`, `impl`
- Option/Result: `Option[T]`, `Result[T, E]`

### Control Flow

- `if / else`
- `while`, `break`, `continue`
- `return`
- `match` (statement and expression) with exhaustiveness checks

### Builtins

`print`, `len`, `clone`, `push`, `pop`,  
`Some`, `None`, `Ok`, `Err`,  
`is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `unwrap`, `expect`

### Modules

```moro
import "math.moro" as math;

fn main() {
    print(math.add(2, 3));
}
```

### OOP-lite (self v1)

Moro supports `class`/`impl` methods with an explicit self-update pattern:

```moro
class Counter {
    value: i32,

    fn new(v: i32) -> Counter {
        return Counter { value: v };
    }

    fn inc(mut self) -> Counter {
        self.value = self.value + 1;
        return self;
    }

    fn get(self) -> i32 {
        return self.value;
    }
}

fn main() {
    let mut c = Counter.new(0);
    c = c.inc();
    print(c.get());
}
```

## Safety Model (MVP)

- No `unsafe`, no manual free, no null
- `let` is immutable by default; mutation requires `let mut`
- Non-copy values move; use-after-move is rejected (conservative static check + runtime safeguards)
- `Option/Result` are copy when their inner types are copy
- Array bounds are checked at runtime
- Diagnostics include spans where available

## Examples

See [`examples/`](./examples):

- `hello.moro` — basics
- `structs.moro` — structs, field mutation, clone
- `option_result.moro` — Option/Result/match
- `class.moro` — class methods and self-v1 pattern
- `modules/` — imports, module functions, module structs/methods

## Project Structure

- `src/` — lexer, parser, typecheck, interpreter, bytecode VM, C codegen, CLI
- `tests/` — unit/integration/parity tests
- `examples/` — sample `.moro` programs
- `SPEC.md` — draft language spec

## Testing

```bash
cargo test -q
```

The test suite includes a **parity harness** that checks equivalent behavior across `run`, `bcrun`, `bcbuild+ .morobc`, and `build+exe` (when `gcc` is available).

## Limitations

Moro is an MVP. Current limitations include:

- No borrow checker / references / lifetimes (`&`, `&mut`)
- No user-defined enums, generics, traits, or inheritance
- `push/pop` require a mutable identifier array as first argument
- `match` expression arms are expressions (no block arms)
- `.morobc` is a simple versioned JSON format (not compact binary)
- Module visibility/edge cases are still being hardened
- Not production-ready

## License

[MIT](./LICENSE)
