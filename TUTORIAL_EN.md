# Moro Tutorial (English)

Welcome to Moro! This tutorial takes you from your first program to maps,
modules and file I/O. All examples run like this:

```
moro run examples/hello.moro
moro bcrun examples/hello.moro    # via bytecode (cached between runs)
moro build examples/hello.moro    # compile to exe via C
```

## 1. Your first program

```moro
fn main() {
    print("Hello, world!");
}
```

`print(x)` prints a value and adds a newline. The entry point is the `main` function.

See also: [examples/hello.moro](examples/hello.moro),
[examples/string_interpolation.moro](examples/string_interpolation.moro) —
string interpolation: `f"value: {x}"`.

## 2. Variables, types and arithmetic

```moro
fn main() {
    let x = 41;              // immutable variable, type inferred
    let mut y: i64 = 1;      // mutable variable with annotation
    y = y + x;
    print(y);                // 42
    print(0xFF);             // 255 — hex literal
    print(1_000_000);        // underscore separators
    let pi: f64 = 3.14159;
    print(pi * 2.0);         // mixed int/float arithmetic
    print("ab" * 3);         // string repetition: ab ab ab
}
```

Types: `i32`, `i64`, `f64`, `bool`, `string`, arrays `[T]`, `Option[T]`,
`Result[T, E]`, `Map[K, V]`, structs.

Unicode identifiers are supported: `let переменная = 5;`

## 3. Conditions and loops

```moro
fn main() {
    let mut i = 0;
    loop {                       // infinite loop (while true)
        i = i + 1;
        if i >= 3 { break; }
    }
    print(i);                    // 3
    while i > 0 { i = i - 1; }
    for x in [10, 20, 30] { print(x); }
    for j in 0..3 { print(j); }  // range (end exclusive)
}
```

`if` can be an expression: `let s = if ok { "yes" } else { "no" };`

## 4. Functions

```moro
fn fib(n: i64) -> i64 {
    if n <= 1 { return n; }
    return fib(n - 1) + fib(n - 2);
}

fn main() {
    print(fib(10)); // 55
}
```

Functions can be called before their declaration (forward references work).

## 5. Structs and methods

```moro
struct Point { x: i64, y: i64 }

impl Point {
    pub fn len2(self) -> i64 { return self.x * self.x + self.y * self.y; }
    pub fn origin() -> Point { return Point { x: 0, y: 0 }; }
}

fn main() {
    let p = Point { x: 3, y: 4 };
    print(p.len2());        // 25
    let x = 1;
    let y = 2;
    let q = Point { x, y }; // shorthand: fields from variables of the same names
    print(q.x + q.y);       // 3
}
```

See also: [examples/structs.moro](examples/structs.moro), [examples/class.moro](examples/class.moro).

## 6. Option and Result

`Option[T]` — a value may be absent (`None` / `Some(v)`), `Result[T, E]` —
success or error (`Ok(v)` / `Err(e)`). Unpacking: builtin `unwrap(x)` and
`expect(x, "error text")`, plus the `?` operator inside a function returning
Option/Result:

```moro
fn find(xs: [i64], v: i64) -> Option[i64] {
    for x in xs {
        if x == v { return Some(x); }
    }
    return None;
}

fn main() {
    let r = find([1, 2, 3], 2);
    if is_some(r) { print(unwrap(r)); }   // 2
    print(unwrap_or(r, 0));                 // fallback 2
    let missing = find([1], 9);
    print(is_none(missing));                // true
}
```

See also: [examples/option_result.moro](examples/option_result.moro).

## 7. Strings and arrays

Strings are indexed by characters (**`s[i]` returns a one-character string**),
`\n`, `\t`, `\\`, `\"`, `\0` and `\u{41}` are supported:

```moro
fn main() {
    let s = "  Hello, Moro!  ";
    print(s.trim());
    print(len("x\0y"));                    // 3 — builtin NUL is counted everywhere
    print(s[2]);                           // H
    print(contains(s, "Moro"));            // true
    print(replace("a-b-a", "a", "x"));     // x-b-x
    let parts = split("1,2,3", ",");
    print(len(parts));                     // 3
    print(join(["a", "b"], "-"));          // a-b
    print(index_of(s, "Moro"));            // 9
    print(substring("foobar", 3, 3));      // bar
    print(to_upper("Moro"));               // MORO
    print(to_lower("MORO"));               // moro
    print(repeat("ab", 3));                // ababab
}
```

Arrays: `push(xs, v)`, `pop(xs)` (returns Option), `xs[i]`, `len(xs)`,
`for x in xs`. Sorting: `sort(xs)` sorts **in place** (needs `let mut`):

```moro
fn main() {
    let mut xs = [3, 1, 2];
    sort(xs);
    print(xs[0]);  // 1
    print(xs[2]);  // 3
}
```

See also: [examples/sort.moro](examples/sort.moro).

## 8. Maps

`Map[K, V]` — an associative array. Keys: `string`, `i32` or `i64`. An empty map
is created via `map_new()` with a type annotation:

```moro
fn main() {
    let mut counts: Map[string, i64] = map_new();
    map_insert(counts, "apple", 3);
    map_insert(counts, "apple", 5);        // overwrite existing key
    map_insert(counts, "pear", 1);
    print(len(counts));                    // 2
    print(unwrap(map_get(counts, "apple"))); // 5
    print(map_contains(counts, "pear"));   // true
    print(unwrap(map_remove(counts, "pear"))); // 1
    print(len(counts));                    // 1
    print(is_none(map_get(counts, "kiwi")));   // true
}
```

Maps are shared: an insert through an alias is visible everywhere. `clone(m)` makes
a deep copy. Map equality is pairwise by insertion order.

See also: [examples/hashmap.moro](examples/hashmap.moro).

## 9. Math

`abs`, `min`, `max`, `clamp(x, lo, hi)`, `sign`, `pow(a, b)`, `sqrt(x)`:

```moro
fn main() {
    print(sqrt(16.0));   // 4
    print(sqrt(2));      // ~1.414 (integer is converted to f64)
    print(pow(2, 10));   // 1024
    print(clamp(15, 0, 10)); // 10
}
```

## 10. Files and I/O

```moro
fn main() {
    let r = read_file("data.txt");        // Result[string, string]
    if is_ok(r) {
        let text = unwrap(r);
        print(text);
    }
    let w = write_file("out.txt", "hello"); // Result[i64, string] — bytes written
    print(is_ok(w));
    print(file_exists("out.txt"));        // true
    let line = read_line();               // also Result — a line from stdin
    print(args());                        // command-line arguments after --
    print(env_get("PATH") != "");         // true, environment
}
```

See also: [examples/file_io.moro](examples/file_io.moro).

## 11. Modules

File `lib.moro`:

```moro
pub fn double(n: i64) -> i64 { return n * 2; }
pub struct Counter { n: i64 }
impl Counter {
    pub fn get(self) -> i64 { return self.n; }
}
pub fn make_counter(start: i64) -> Counter { return Counter { n: start }; }
```

File `main.moro`:

```moro
import "lib.moro" as lib;

fn main() {
    print(lib.double(21));                  // 42
    let c = lib.make_counter(7);
    print(c.get());                         // 7 — method of an imported struct
}
```

Imports are relative file paths. Visibility: only `pub` entities are visible from outside.

See also: [examples/modules/main.moro](examples/modules/main.moro).

## 12. Enums

An enum is a type with several variants (a sum type). Variants can be without data
and with tuple fields of different types:

```
enum Color { Red, Green, Blue }

enum Shape {
    Circle(f64),
    Rect(f64, f64),
    Point,
}

let c = Color::Red;              // variant without data
let s = Shape::Circle(2.0);      // variant with data
print(c);                        // Red
print(s);                        // Circle(2)
```

Construction is `EnumName::Variant(args)`. The type of a variant is the enum itself, so enums
can be stored in arrays, returned from functions and make recursive types
(`enum IntList { Nil, Cons(i64, IntList) }`).

Deconstruction is via `match`; variant fields bind like ordinary variables,
and literals can be matched inside a variant:

```
match Shape::Rect(3.0, 4.0) {
    Shape::Circle(r) => { print(r); }
    Shape::Rect(w, h) => { print(w * h); }   // 12
    Shape::Point => { print(0); }
}

match cmd {
    Command::Move(0) => { print("at the start"); }  // nested literal
    Command::Move(n) => { print(n); }
    Command::Quit => { print("exit"); }
}
```

A match on an enum must cover all variants (or have a `_` arm or a binding
pattern `x => ...` — such patterns now work everywhere). Enum values are non-copy,
like structs: after use a variable counts as moved. In version 1.3
enums are still only in the same file, but `x.clone()` now works for enums
and structs (an own `clone` method from `impl`, if present, wins), `impl` blocks for
enums are available (methods, `match` on `self`, static calls like `Color.red()`),
and `match` gained struct patterns: `Point { x, y }`, `Point { x: px, .. }`.

## 13. Closures

Functions can be created right in an expression — lambdas (anonymous functions):

```moro
fn main() {
    let add = fn(x: i64, y: i64) -> i64 { return x + y; };
    print(add(2, 3)); // 5
}
```

A lambda body is a block `{ ... }`, like a normal function's: the result is returned only by an explicit `return` (a tail expression is just a statement, not a return). If a lambda returns a value, the `-> Type` annotation is required; without it the lambda returns `()`, and `return x;` inside it is a type error.

A lambda captures variables by value at creation time (snapshot): later changes to captured variables are not visible inside:

```moro
fn main() {
    let mut n: i64 = 10;
    let f = fn(x: i64) -> i64 { return x + n; };
    n = 99;
    print(f(1)); // 11, not 100
}
```

Lambda parameters shadow captured names. A lambda is not recursive: its own `let f = fn...` name is undefined inside the body (`unknown function 'f'`). If a variable was already moved before the lambda was created, using it inside is a `use of moved value` error.

Named functions can also be used as values:

```moro
fn inc(x: i64) -> i64 { return x + 1; }
fn main() {
    let g = inc;
    print(g(41)); // 42
}
```

Calling through a variable, a field, an index, or directly on an expression works the same: `(fn(x: i64) -> i64 { return x * 2; })(21)` — `42`. Builtin functions (`len`, `print`, etc.) cannot be values: `let f = len;` is an `undefined variable` error.

Functions print as `<fn>` and compare by identity: the same function with equal captures equals itself (`f == f`).

## 14. Generics

Type parameters are declared in angle brackets on structs, functions, enums and `impl` blocks, and concrete types are given in square brackets at the use site:

```moro
fn id<T>(x: T) -> T { return x; }

struct Pair<T, U> { first: T, second: U }

impl Pair<T, U> {
    fn first(self) -> T { return self.first; }
}

enum Choice<T> { Wrap(T), Empty }

fn main() {
    print(id(42));        // 42
    print(id("hi"));      // hi
    let p: Pair[i32, string] = Pair { first: 1, second: "x" };
    print(p.first());     // 1
    let c: Choice[i32] = Choice::Wrap(9);
    match c {
        Choice::Wrap(v) => print(v),   // 9
        Choice::Empty => print(0),
    }
}
```

Type arguments are usually inferred from call arguments, struct fields and the expected type (for example, from a variable annotation), so giving them explicitly is optional. Explicit arguments are checked for arity and field types: `Pair[i32]` for a struct with two parameters is the error `struct 'Pair' expects 2 type argument(s), got 1`, and a parameter that cannot be inferred gives a `cannot infer` error.

Generics are checked at the type-checking stage and erased at runtime: the interpreter, the bytecode VM and the C backend run the same program identically. A generic function can be assigned to a variable — parameters are inferred on every call: `let f = id; print(f(3)); print(f("x"));`.

Imported enums can be constructed directly by qualified name — `lib.Choice[i32]::Wrap(7)`. The pattern can be written either qualified (`lib.Choice::Wrap(v)`) or with the plain name (`Choice::Wrap(v)`) — matching is suffix-based in both directions:

```moro
// lib.moro
pub enum Choice<T> { Wrap(T), Empty }
pub fn make9() -> Choice[i32] { return Choice::Wrap(9); }
pub fn unwrap9(c: Choice[i32]) -> i32 {
    match c {
        Choice::Wrap(v) => { return v; }
        Choice::Empty => { return 0; }
    }
}
```

```moro
// main.moro
import "lib.moro" as lib;
fn main() {
    let c = lib.Choice[i32]::Wrap(7);
    match c {
        Choice::Wrap(v) => print(v),   // 7
        Choice::Empty => print(0),
    }
    print(lib.unwrap9(lib.make9()));   // 9
}
```

Across modules, plain and qualified names of the same enum are compatible: a `Choice[string]` value constructed in main can be passed to a function from lib expecting `lib::Choice[string]`, and vice versa; `==` and `!=` for such values compare variant and payload. Unrelated enums (`a::E` and `b::E`) remain incompatible — the typechecker will not let you compare them.

## 15. REPL

Interactive session: `moro repl`. Expressions print their result, variables and
functions persist between lines, exit with `exit`/`quit`:

```
» let x = 41;
» x + 1
42
» fn double(n: i32) -> i32 { return n * 2; }
» double(x)
82
```

## 16. Traits

A trait is a contract: method signatures without bodies. An implementation via `impl Trait for Type` must be complete and signature-exact.

```moro
trait Shape {
    fn area(self) -> i64;
}

struct Sq { s: i64 }

impl Shape for Sq {
    fn area(self) -> i64 { return self.s * self.s; }
}

fn main() {
    let q = Sq { s: 5 };
    print(q.area());
}
```

Output:

```
25
```

## 17. Errors

Runtime errors are the same in all backends (interpreter, bytecode, C):

```
main.moro:3:20: RuntimeError: division by zero
```

Format: `path:line:column: RuntimeError: message`. In bytecode, positions are stored
in BC v6 format — old `.morobc` files (v5 and earlier) are rejected with
`unsupported bytecode version {v} (expected 6)`; regenerate via `moro bcbuild`.

## 18. What's new in 2.0

- **Match guards**: match arms may carry a guard (`pattern if cond => body`) —
  a guard fires only when the condition is true.
- **Literals like `.5`**: `.5` and `.25` now lex as floats.
- **Nested block comments**: `/* ... /* ... */ ... */` — a block comment ends
  only at its matching `*/`.
- **Composite trait type arguments**: `impl Box<Option[i64]> for Sq` — trait
  type arguments may be composite (`Option[...]`, `[...]`).
- **Strings**: `s[i]` and `substring(s, start, len)` index/slice strings by chars.

```moro
fn main() {
    print(.5);                 // float literal 0.5 without digits before the dot
    /* outer /* inner */ still outer */
    let s = "hello";
    print(s[1]);              // e
    print(substring(s, 1, 2)); // el
}
```

## Standard library (briefly)

- Strings: `len`, `trim`, `to_upper`, `to_lower`, `repeat`, `contains`, `starts_with`, `ends_with`, `replace`,
  `split`, `join`, `char_at` (Option), `substring`, `index_of`, `to_string`,
  `parse_int` (Result), `parse_float` (Result), `is_empty`; dot methods work too (`s.trim()`, `xs.len()`).
- Arrays: `push`, `pop`, `len`, `sort`, `reverse`, `clone`.
- Maps: `map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`, `map_keys`, `map_values`, `len`, `clone`.
- Option/Result: `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap`, `expect`,
  `unwrap_or`, `ok_or`, the `?` operator.
- Files/process: `read_file`, `write_file`, `file_exists`, `read_line`, `args`, `env_get`, `exit`.
- Math: `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `sqrt`.
- Misc: `print`, `assert(cond, "msg")`, `panic("msg")`.

Full specification — [SPEC.md](SPEC.md), changelog — [CHANGELOG.md](CHANGELOG.md).
