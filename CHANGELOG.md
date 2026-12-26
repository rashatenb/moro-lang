# Changelog / История изменений

All notable changes to **Moro** are documented here, from the first version to the latest current state.

Все заметные изменения **Moro** документированы здесь — от первой версии до текущего актуального состояния.

## [2.0.0] - в разработке (unreleased)

### Added
- **Match guards**: match arms may now carry a guard (`pattern if condition => body`) in statement and expression matches; a guarded arm only fires when the guard evaluates to true, otherwise matching falls through to the next arm. The guard must have type `bool` (compile error otherwise), and a guarded arm does not count toward exhaustiveness. Identical across interpreter/VM/C backends.
- Leading-dot float literals: `.5` and `.25` now lex as floats (previously a parse error).
- **Binary `.morobc` format (v11)**: `bcbuild` now writes a compact binary file (magic `MOROBC` + u32 version + bincode payload) instead of pretty JSON. `bcrun` still reads legacy JSON files whose version matches, and rejects other versions (including pre-v11 JSON) with a clean "unsupported bytecode version" error; truncated/corrupt files report a deserialize error instead of panicking.
- Implicit tail return: in a function or lambda with a declared non-Unit return type, the last expression statement (or a trailing statement-match whose arms yield values) now counts as the return value — `fn f() -> i64 { 5 }`, `fn f(x: i64) -> i64 { match x { ... } }`, and tail-expression lambdas are accepted and agree across interpreter/VM/C (previously a TypeError "may not return a value on all paths"). Functions without a return type keep the old behavior (trailing expression evaluated and discarded).
- Nested block comments: `/* ... /* ... */ ... */` are now properly nested instead of ending at the first `*/`.
- Block statements: a bare `{ ... }` block may now appear as a statement, introducing a nested scope (shadowing works, variables do not leak out; `return`/`break`/`continue` inside propagate normally). Identical across interpreter/VM/C backends.
- **Moro Checker (stage 2)**: automatic read-only borrows. The checker infers per-parameter read-only usage from callee bodies (greatest fixpoint); passing an argument to a read-only parameter no longer moves the caller's variable, so it can be reused afterwards and across loop iterations. Mutating/escaping uses still move. Typechecker-only change, identical across interpreter/VM/C backends.
- **Moro Checker (stage 3)**: non-consuming expression positions no longer move their operands: binary operands (`s + "!"` then reuse `s`), parenthesized operands (`(s) + "!"`), interpolated-string parts (`f"v={s}"`), if-expression branches are now independent (moving in one branch does not affect the other), match scrutinees (statement and expression), `join(arr, sep)`, and the string arguments of `expect`/`read_file`/`write_file`/`file_exists`/`env_get`/`panic`/`assert`. The interpreter peeks these positions too, so accepted programs behave identically in all backends. Genuine moves (assignment, return, consumed-function arguments, closure-call arguments) still move.
- **Moro Checker (stage 4)**: borrow-summary inference now aligns with the checker's peek semantics for statement-match scrutinees and `?` (`Try`): a parameter only used as a statement-match scrutinee, or only unwrapped into a read-only call (`shout(r?)`), is now inferred read-only, so the caller can reuse it afterwards. Previously the summary walker consumed in these positions and produced spurious "use of moved value" errors at call sites. Genuine consumption through `?` (e.g. `let s = r?;`) still moves.

- **Traits**: `trait T { fn f(self); ... }` declares method signatures; `impl T for Type { fn f(self) { ... } }` implements them. An implementation must be complete and signature-exact; extra or missing methods, signature mismatches, unknown trait, duplicate trait/impl are compile errors in every backend. Generic traits: `trait Box<T> { fn get(self) -> T; }` + `impl Box<i64> for Type { ... }` — the impl's type arguments are unified against the trait's signatures (wrong type or arity is a compile error).
- **Multiple inheritance**: `struct`/`class Child(Base1, Base2) { ... }` — base fields (recursively, in listed order) come before own fields and must all appear in literals/patterns; base-body methods are copied with the derived `self` type. An own method may override an inherited one with a matching signature. Duplicate fields, a method inherited from two bases without an override, cyclic/unknown bases, and base/derived type-parameter mismatches are compile errors in every backend. Methods from base `impl` blocks are not inherited.
- CI/docs polish: a clippy gate (`cargo clippy --all-targets -- -D warnings`, Linux) was added to CI; SPEC and README were brought in line with the binary `.morobc` v11 format (the stale "JSON envelope, BC_VERSION=10" text is gone) and now document the MinGW/ASan limitation (no libasan — the examples' generated C is audited with `gcc -fanalyzer` instead).

### Fixed
- Generic trait impls now accept composite type arguments (`impl Box<Option[i64]> for Sq`, `impl Box<[i64]> for Sq`): the parser reads full types inside `<...>` for trait impls and the checker unifies them against the trait signatures (previously a parse error; simple arguments like `impl Box<i64> for Sq` are unchanged). Arity is also checked for traits with no methods.
- Maturity polish for 2.0: removed beta warnings from `--version`/usage and the package description; README now describes the 2.0 core as stable with documented limitations, and `examples/` are covered by a smoke test (`examples_run`) so they cannot silently rot.
- Implicit tail return no longer desugars a trailing expression after an unconditional `return` (`fn f(x: i64) -> i64 { return x; print(999); }` previously failed with a spurious "return type mismatch: expected i64, got ()").
- Bool match exhaustiveness: `match b { true => ..., false => ... }` is now accepted in statement and expression matches (both `true` and `false` arms are required; a single arm still yields "non-exhaustive match on bool"). Previously bool was never counted exhaustive even with both arms.
- `-9223372036854775808` (i64 min) now lexes correctly: the literal `9223372036854775808` (= 2^63) is accepted and negated by the unary minus, yielding `i64::MIN` (previously a LexError: integer literal out of range).
- Typechecker: a block ending in `return v` is now typed as the type of `v` (diverging) instead of `()`, so match arms and if-branches containing returns unify correctly — `return match n { 1 => { return "one"; } _ => { return "other"; } }` is accepted (previously a spurious "expected (), got ..." TypeError).
- String `s[i]`, `substring(s, start, len)` and string index in the interpreter and bytecode VM no longer materialize the whole string into `Vec<char>` for indexing/substring; only the needed characters are collected.
- Interpreter `assert`: the message argument is now evaluated eagerly, matching VM/C (previously the message expression was skipped entirely when the condition was true, so side effects in it diverged: `assert(true, m())` printed from `m()` in VM/C but not in the interpreter).
- `unwrap_or`/`ok_or`: the default/error argument is now evaluated eagerly in all backends (previously the interpreter and C backend skipped it when the option was `Some`, while the VM evaluated it — side effects in the default argument diverged between backends).
- Indexing `target[i]`: the interpreter now evaluates the target before the index, matching VM/C (previously the index was evaluated first, so side effects in `t()[i()]` diverged).
- Interpolated string parts: the C backend now evaluates the parts left-to-right, matching the interpreter/VM (previously the nested `mv_add` calls evaluated right-to-left under gcc, so side-effecting part expressions diverged).
- Assignment places (`a[i] = v`, `obj.f = v`, including nested paths like `a[i1()][i2()] = v()`): the interpreter and C backend now evaluate the place path first (inner-to-outer), then the index, then the value — matching the VM (previously the interpreter/C evaluated the index and value before the place path, so side effects in `cs[idx()].v = val()` diverged, and a place-path bounds error fired after the value's side effects instead of before).
- C backend: runtime-error span for nested index-assignment place-path bounds errors (e.g. `a[0][5] = 9` on `[[i64]]`) now uses the statement span, matching the interpreter/VM (previously the span came from the inner index expression).
- Place-taking builtins (`push`/`pop`/`sort`/`reverse`/`map_insert`, function and method forms, including nested places like `a[i1()][i2()].push(v())`): the interpreter and C backend now evaluate the place path first (inner-to-outer), then the value arguments — matching the VM (previously the interpreter evaluated the value before the place path, and the C backend evaluated nested lvalue indices right-to-left, so side-effecting index expressions diverged).
- `string * count`: a negative count now raises `RuntimeError: string * count must be non-negative` in all backends (previously it silently produced an empty string, unlike `repeat()` which already required a non-negative count).
- `.clone()` method: the interpreter now supports it on strings, arrays and maps (previously `RuntimeError: string has no method 'clone'` while VM/C succeeded); the C backend now rejects `.clone()` on integers/bools/floats/Option/Result with the same runtime error as the interpreter/VM (previously it silently cloned any value).
- C backend: integer width now follows the declared type at `let`/assignment/parameter/return boundaries (`mv_to_i64`/`mv_to_i32` re-tag; an out-of-i32-range value stays `i64`, matching the interpreter's promotion semantics), so runtime errors that name the type (e.g. `cannot call method 'clone' on i64`) match the interpreter/VM (previously `i64`-declared variables holding small literals reported `i32`).
- C backend: declared-width coercion extended to `[i32]`/`[i64]` array elements (including nested `[[i32]]`), `Option`/`Result` payloads, and lambda return types; integer literals inside array/enum/struct/`Some`/`Ok`/`Err` constructions now default to `i64` like the interpreter. The coercion helpers copy instead of mutating, so a caller's array is never re-tagged by a callee expecting `[i32]`.
- C backend: declared-width coercion is now fully recursive (`mv_coerce_i32`/`mv_coerce_i64` with a Result-side mode): arbitrary nesting (`[[[i32]]]`, `Option[[i32]]`, `[Option[i32]]`, `Result[[i32], _]`), and a `Result` payload coerces only on the annotated side (in `Result[i32, i64]` an `Err` payload stays `i64`), matching the interpreter/VM at any depth.
- C backend: nested `Result` width coercion now selects the annotated side independently at each nesting level (base-3 mode code), so e.g. `Result[Result[string, i32], i64]` holding `Ok(Err(5))` reports `i32` (not `i64`) in type-naming runtime errors, matching the interpreter/VM. The coercion helpers no longer leak a reference on nested copies.
- C backend: runtime-error span for dot-method calls (`mv_dot_method` dispatch, e.g. `h().clone()`) now comes from the method-call site, matching the interpreter/VM.
- Mutable-root moved check hardened: `push`/`pop`/`sort`/`reverse` on a moved variable are compile errors in every backend.
- `map_remove` on an immutable map is now rejected at compile time (`map_remove() requires a mutable array`), consistent with `map_insert`.
- Nested imports work in the interpreter: a module importing another module (`main -> mid -> inner`) now resolves correctly (previously `run` failed with an undefined-variable runtime error while VM/C succeeded).
- Per-module import-alias resolution in all backends: two modules importing different files under the same alias (`import "xlib.moro" as lib` vs `import "ylib.moro" as lib`) no longer collide (previously the last registration won for all callers).
- Transitive pub structs/enums: values whose type comes from an indirectly imported module (e.g. `inner::Wrap` returned by `mid`) are now usable in the importing file; imported enum types in function signatures validate correctly.
- Same-stem module collision fixed: two imported files with the same file name in different directories (`d1/lib.moro`, `d2/lib.moro`) no longer collide in the VM (wrong function called) and the C backend (duplicate symbol redefinition); each module now gets a unique mangled name.
- C backend: method calls on structs from imported modules (directly or transitively) no longer fail with `method not found` at runtime; method candidates are now deduplicated by C symbol and runtime dispatch compares against the bare type name.
- Methods of imported enums (`impl` blocks in imported modules) now work in all backends: previously the typechecker rejected them with `unknown method 'alias::Enum.method'`, the interpreter failed at runtime with `unknown method`, while the C backend already worked.
- Interpreter: generic type parameters instantiated with struct/enum values (e.g. `Box[Box[i64]].get().get()`, `id<T>(struct_value)`) no longer fail with a spurious runtime `type mismatch: expected T, got Box`; VM/C already handled these.
- C backend runtime-error span for `assert` and `substring` now matches the interpreter/VM (span taken from the call site).
- Integer-to-f64 coercion at typed bindings (`let`, parameters, returns) is now applied in the VM and C backends like in the interpreter (previously `let x: f64 = 5; x / 2` gave integer division `2` in VM/C vs `2.5` in the interpreter). Bytecode format bumped to v10.
- C-backend coercion generalized to a recursive spec worker (`mv_coerce_spec`): both `Result` sides and `Map` keys/values now coerce like the interpreter (previously the err side of e.g. `Result[i64, f64]` stayed integer in C and wrapped on overflow).
- Typechecker: expected-type propagation for `None`/`Ok`/`Err`/`Some` in comparisons, array literals, if-branches and block results — `x == None`, `let a: [Option[i64]] = [Some(3), None]`, `if c { Some(9) } else { None }`, and `join([], "-")` are now accepted (previously spurious "cannot infer" TypeErrors).
- CLI: unknown subcommand now reports `Unknown command: <name>` immediately instead of a misleading missing-file error.
- `moro fmt` now handles nested block comments (`/* ... /* ... */ ... */`) correctly: longest-match scanning tracks comment depth, previously the formatter ended the comment at the first `*/` and produced unparsable output.
- `moro fmt` no longer reformats (rewrites) syntactically broken files: the source is parsed first, the file is left byte-identical, and the command exits with code 1 and a ParseError (previously it exited 0 and reformatted the broken text).
- Match exhaustiveness: nested payload patterns inside enum variants now count toward coverage — `E::A(Some(v))` together with `E::A(None)`, `E::W(Ok(v))` with `E::W(Err(e))`, or `E::P(true)` with `E::P(false)` now satisfy exhaustiveness (previously falsely rejected as non-exhaustive). Struct patterns follow the same partition rule: `P { x: Some(v), y }` together with `P { x: None, y }` (for an `Option[i64]` field) satisfies exhaustiveness.
- C backend: span диагностики index-assign выхода за границы теперь берётся из span statement (как в интерпретаторе) и для вложенных index-assign (`a[0][5] = 9`) совпадает с интерпретатором/VM.
- C backend runtime-error span for `repeat`/`unwrap`/`expect`/`panic` with complex arguments (calls, arithmetic) now taken from the call site, matching the interpreter/VM (previously the span leaked from the last-executed sub-expression of an argument).
- Parity coverage for exotic lvalue places and module edges: `sort`/`reverse`/push-method on nested places (`a[0]`), module privacy (private functions/types rejected everywhere, public functions returning private types usable as opaque pass-through values), and cyclic-import rejection are now locked in by parity tests and documented in SPEC.md (which also reflects `BC_VERSION=10` and the full place-path support). Generated C for the examples is clean under `gcc -Wall -Wextra -fanalyzer` apart from unused-runtime-helper warnings.
- C backend: all runtime allocations now go through checked helpers (`mv_xmalloc`/`mv_xcalloc`/`mv_xrealloc`/`mv_xstrdup`); an allocation failure is a span-prefixed `RuntimeError: out of memory` instead of a possible null dereference (OOM paths previously flagged by `gcc -fanalyzer`).
- Typechecker hint: an unknown type from an imported module now hints "(no accessible types declared)" instead of the misleading "(no types declared)" when the module does declare types, just none that are visible.
- Release-readiness audit: error-path differential probes (unwrap/expect, overflow wraps, Unicode indexing, float formatting, Map print ordering, malformed `.morobc` inputs, CLI edges) are identical across interpreter/VM/C including exit codes, and SPEC §5 now states diagnostics are identical across backends (previously "may vary slightly").

## [1.10] - 2026-12-18

Public version line: `moro v1.10`.

### Added
- **Moro Checker (stage 1)**: ownership analysis at compile time. Use-after-move is now a compile error in every backend, consistently — the `moved` state also flows through loop iterations (loop fixpoint): a value moved inside a loop body and not re-created by assignment cannot be used on the next iteration. Previously the interpreter caught this at runtime while the bytecode VM and the C backend silently reused the moved value. The legal pattern `consume(s); s = "x";` inside a loop stays accepted.

## [1.9] - 2026-12-18

Public version line: `moro v1.9`.

## [1.8.6] - 2026-12-18

Public version line: `moro v1.8.6`.

### Fixed
- Bytecode формат повышен до `BC_VERSION=9`.
- Bytecode VM и C-бэкенд: span диагностики index-assign выхода за границы приведён к интерпретатору (для одиночного индекса совпадает; для вложенных index-assign в C бэкенде колонка скобки может отличаться — известное ограничение; в 2.0.0 это ограничение устранено).

## [1.8.4] - 2026-12-18

Public version line: `moro v1.8.4`.

### Fixed
- C-бэкенд: переопределение переменной в той же области видимости (`let x = 1; let x = 2;`) больше не даёт ошибку компилятора `redefinition of m_x` — каждая декларация получает уникальное C-имя, ссылки резолвятся к последней.
- Bytecode VM: тень переменной во вложенном блоке больше не протекает наружу (после блока восстанавливается внешнее значение); переменная цикла `for` больше не ломает итерацию при тени внешнего имени и не затирает внешнюю переменную после цикла. Формат байткода повышен до `BC_VERSION=8` (старые кэши автоматически инвалидируются).

## [1.8.3] - 2026-12-17

Public version line: `moro v1.8.3`.

### Fixed
- C-бэкенд: флаги сборки `-fwrapv` — переполнение знаковых целых теперь строго определено как wrap (как в интерпретаторе и VM) и не является UB при `-O2`.

## [1.8.2] - 2026-12-17

Public version line: `moro v1.8.2`.

### Fixed
- C-бэкенд: `min`/`max`/`clamp` для f64 при равенстве ±0 теперь возвращают второй аргумент, как интерпретатор и VM (раньше libm fmin/fmax различались по знаку нуля); поведение при NaN сохранено.

## [1.8.1] - 2026-12-17

Public version line: `moro v1.8.1`.

### Fixed
- C-бэкенд: защита от UB при унарном минусе для `INT64_MIN` и `INT32_MIN` (wrap-семантика Rust: `INT64_MIN`, `2147483648`).
- C-бэкенд: `abs(i32::MIN)` даёт `2147483648` (`i64`), как интерпретатор и VM (раньше оставался `-2147483648`); `clamp` и `pow` со смешанными целочисленными тегами `i32`/`i64` больше не падают с runtime panic.
- Интерпретатор и bytecode VM: `pow` с показателем больше `u32::MAX` больше не обрезает показатель до `u32` — степень считается по `u64`, как в C-бэкенде.

## [1.8] - 2026-12-16

Public version line: `moro v1.8`.

### Fixed
- C-бэкенд: печать `f64` теперь использует кратчайшее представление, восстанавливающее значение (поиск точности 1..17), как Rust Display в интерпретаторе и VM (ранее поднормальные числа печатались с мусором в хвосте).
- C-бэкенд (Windows): stdout/stderr переведены в бинарный режим — вывод больше не превращается в CRLF, байт-в-байт как в интерпретаторе и VM.
- C-бэкенд: защита от UB при `INT64_MIN / -1` и `INT64_MIN % -1` (результаты как в wrapping-семантике Rust).
- Интерпретатор: целочисленная арифметика `i32` (`+`, `-`, `*`, `/`, `%`, унарный минус) вычисляется в `i64` без переполнения в i32 — как bytecode VM и C-бэкенд; `pow` со смешанными тегами `i32`/`i64` даёт результат `i64`, `clamp` со смешанными целочисленными тегами работает (результат `i64`).
- Интерпретатор: аннотация типа `i32` на значении вне диапазона больше не даёт runtime error `i32 out of range` — значение остаётся `i64`, как в bytecode VM и C-бэкенде.

### Fixed (docs)
- SPEC.md, TUTORIAL.md, TUTORIAL_EN.md: списки builtin синхронизированы с кодом (добавлены отсутствовавшие `panic`, `assert`, `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `map_*`, `sort`, `sqrt`, `parse_float`, `is_empty`, `reverse` и др.).

### Verification
- Пробные батчи (строки, коллекции, файлы, парсинг, рекурсия до 50k кадров) — идентичны во всех трёх режимах, включая отрицательные кейсы (`substring`/`char_at` вне границ, отсутствующие файлы, битые числа).

## [1.7.1] - 2026-12-16

Public version for this patch release: **v1.7.1**. Cargo.toml keeps `1.7.1` (three-component); `moro --version` prints `moro v1.7.1`.

### Fixed
- Интерпретатор: `repeat(s, n)` теперь принимает счётчик `i32` (раньше — только `i64`), как bytecode VM и C-бэкенд.
- C-бэкенд: `to_upper`/`to_lower` теперь выполняют полный Unicode case mapping (ß→SS, лигатуры ﬀ/ﬁ/ﬂ, финальная сигма Σ→ς в конце слова, İ→i+U+0307) — байт-в-байт как интерпретатор и bytecode VM.

## [1.7] - 2026-12-16

### Added
- Блок-ветки в `match`-expression: ветки могут быть блоками `{ ... }`, значение блока — последнее выражение (как в `if`-expression). Пример: `let r = match c { Wrap(v) => { let y = v + 1; y * 10 }, Empty => { 0 } };`
- Строковые builtin: `to_upper(s)`, `to_lower(s)` (Unicode case mapping, включая кириллицу), `repeat(s, n)` (отрицательный `n` — runtime error).

### Fixed
- Документация: убраны устаревшие ограничения «нет user-defined enum/generics» (README/SPEC), исправлен `BC_VERSION=1` → `6` в SPEC.

## [1.6] - 2026-12-16

Public version is two-component: **v1.6**. Cargo.toml keeps `1.6.0` (three-component); `moro --version` prints `moro v1.6`.

- Хвосты enum'ов между модулями исправлены: plain-значение assignable в квалифицированный тип и обратно (`Choice[string]` <-> `lib::Choice[string]`), равенство/неравенство enum'ов и структур со суффикс-совпадающими именами работает во всех бэкендах; `a::E` и `b::E` по-прежнему несовместимы.
- Выбор модуля для fn-значений в интерпретаторе исправлен: origin хранится в самом значении функции, одинаковые `helper` в разных модулях больше не зависят от порядка хэша.
- **Английский учебник**: добавлен `TUTORIAL_EN.md` (полный перевод; в README сначала русский `TUTORIAL.md`, затем английский). §14 русского учебника теперь описывает квалифицированные enum-конструкторы и межмодульную присваиваемость.

## [1.5.1] - 2026-12-15

Public version for this patch release: **v1.5.1**. Cargo.toml keeps `1.5.1` (three-component); `moro --version` prints `moro v1.5.1`.

### Fixed
- **Qualified enum constructors and patterns**: `lib.Choice::Wrap(1)`, `lib.Choice[i32]::Wrap(7)`, and qualified patterns `lib.Choice::Wrap(v)` now parse and work identically in the interpreter, the bytecode VM, and the C backend (previously the parser rejected `::` after a qualified enum name in all backends; see the known-edge note in [1.5] below). Pattern matching is suffix-aware, so plain (`Choice::Wrap`) and qualified (`lib.Choice::Wrap`) names interoperate; enum equality still compares the full stored enum name.

## [1.5] - 2026-12-14

Public version is two-component: **v1.5**. Cargo.toml keeps `1.5.0` (three-component); `moro --version` prints `moro v1.5`.

### Added
- **Generics (typecheck-level)**: type parameters in angle brackets on declarations — `struct Pair<T, U>`, `fn id<T>(x: T) -> T`, `enum Choice<T>`, `impl Pair<T, U>` — and type arguments in square brackets at use sites: `Pair[i32, string]` in type positions and struct literals (`Pair[i32, string] { ... }`), `Choice[i32]::Wrap(9)` for enum constructs. Arguments are inferred from call arguments, receiver/field types, and the expected return type (e.g. `let x: Option[i32] = nothing();`); explicit arguments must match arity (`struct 'Pair' expects 2 type argument(s), got 1`) and field/payload types. Runtime backends are unchanged (values are dynamically tagged / type-erased), so generic code behaves identically in the interpreter, the bytecode VM, and C.

### Fixed
- **Generic functions as values**: `let f = id;` then `f(3)` / `f("s")` infers per call in all backends. Lambdas inside generic functions may use the enclosing type parameters (`fn(y: T) -> T` inside `fn apply<T>(...)`).
- **Imported generic enums**: module enums are registered in importing units (`lib.Choice[i32]` annotations and matching work across modules, including functions that take and return imported generic enums).
- **Nested `Self`**: `Option[Self]`-style nested Self types in method signatures resolve recursively.
- **EnumConstruct explicit type arguments** and **expected-return inference** (see Added above). Uninferable parameters are an error (`cannot infer type parameter 'T' ...`).
- **Interpreter module origins**: plain sibling calls resolve per-module in the interpreter too — two modules may define the same plain function name (`helper()` in each) and each module's internal calls reach its own function, matching the bytecode/C backends. Previously the interpreter registered a plain module name only when it was globally unambiguous.
- **Closure polish** (post-v1.4 audit): plain sibling calls and named-function values inside modules resolve per-module in the bytecode/C backends as well; Map/array captures are deep-snapshotted consistently at closure creation and per call in all backends (later mutations are invisible inside closures).

### Changed
- (none) — the bytecode format remains v6.

Known edge: qualified enum construction from another module (`lib.Choice::Wrap(1)`) is still unsupported by the parser in all backends (patterns use the plain variant name).

## [1.4] - 2026-12-13

Public version is two-component: **v1.4**. Cargo.toml keeps `1.4.0` (three-component); `moro --version` prints `moro v1.4`.

### Added
- **Closures / first-class functions**: lambda literals `fn(x: i64, y: i64) -> i64 { return x + y; }` in expression position (block bodies, explicit `return`); named functions usable as values (`let g = inc;`); immediate calls `(expr)(args)` and calls through fn-valued variables, fields, and indexes. Captures are snapshot-by-value at creation (later mutations are not visible); lambdas are not recursive (their own let-name is undefined inside); a return-type annotation is required for value-returning lambdas (Unit lambdas may omit it); builtins are not values in v1 (`let f = len;` is an error). Function values print as `<fn>` and compare by identity (same function with equal captures). Shadowing order everywhere: locals (incl. closure values) > user functions > builtins > methods.

### Changed
- **Bytecode format bumped to v6**: new ops `MakeClosure`/`CallClosure`; old `.morobc` files (v5 and earlier) are rejected — recompile.
- C backend: `MV_CLOSURE` closures with thunks for named functions as values.

### Fixed
- (none)

## [1.3] - 2026-12-13

Public version is two-component: **v1.3**. Cargo.toml keeps `1.3.0`; `moro --version` prints `moro v1.3`.

### Added
- `parse_float` (global function and string method) returning `Result<f64, string>` with a strict decimal grammar.
- `is_empty` for strings, arrays, and maps (global function and dot methods).
- `map_keys` / `map_values` (+ dot `keys()` / `values()`) in insertion order.
- `reverse` for arrays (global mutable-place builtin and dot method).
- **Struct patterns** in `match`: `Point { x, y }`, `Point { x: px, .. }`, literal/nested subpatterns, `Point {}`; all-catchall struct patterns satisfy exhaustiveness.
- Dot `clone()` fallback for any receiver without a user `clone` method (structs, enums, arrays, maps); a user-defined `clone` still wins.
- **`impl` blocks for enums**: methods with `self`, `match` on self, `Self` return type, static calls like `Color.red()`.
- Differential fuzzer harness committed at `tests/fuzz_diff.py` (deterministic seeds, compares run / bcrun / C modes).

### Changed
- (none)

### Fixed
- (none)

## [1.2] - 2026-12-13

Public version is two-component: **v1.2**. Cargo.toml keeps `1.2.0` only because Cargo requires a patch component; `moro --version` prints `moro v1.2`.

### Added
- **User enums (sum types)**: declare `enum Color { Red, Green, Blue }` and payload variants `enum Shape { Circle(f64), Rect(f64, f64), Point }` in the same file, construct with `Color::Red` / `Shape::Circle(2.0)`, and match with field binds and nested literal patterns (`Command::Move(0) => ...`, `Shape::Rect(w, h) => ...`). Enum matches are exhaustive when every variant is covered (or a wildcard/binding arm is present). Binding patterns (`x => ...`) now work in all matches. Enum values behave like structs (non-copy); print as `Red` / `Circle(2)`. Known v1 limits: enums are same-file only, `clone()` is not available on enum values, and `impl` blocks on enums are not supported yet.
- **Recursive enums**: `enum IntList { Nil, Cons(i64, IntList) }` works in all backends.

### Changed
- **Bytecode format bumped to v5**: new ops `MakeEnum`/`EnumField`/`CheckEnum`. Old `.morobc` files (v4 and earlier) are now rejected with `unsupported bytecode version` — recompile them.
- **`moro fmt`** keeps `::` intact (`Color::Red` no longer becomes `Color: :Red`).

### Fixed
- **Differential audit across all three backends** (102-case harness comparing `run` / `bcrun` / compiled C): runtime panic messages from the C backend (`panic`, `assert`, `substring`) now carry the `RuntimeError: ` prefix like the interpreter/VM; `read_file`/`write_file` errors are fixed language-independent texts in all backends (`cannot open file`, `cannot open file for writing`, `stream did not contain valid UTF-8`) with UTF-8 validation in the C backend; the C backend now evaluates binary operands and multi-argument builtins left-to-right like the other backends (previously unspecified C argument order could reverse observable side effects); the interpreter's `print()` now evaluates all arguments before printing any of them; C `trim()` trims full Unicode whitespace (NBSP, em-space, ideographic space, …) matching Rust; the C code generator escapes non-ASCII string bytes as octal (gcc rejected some `\u{...}` escapes); and `moro` now runs on a large-stack thread so deeply nested programs no longer abort. Linux builds now link `-lm`, so compiled programs using `sqrt`/`fmod`/`fmin`/`fmax` link without undefined-reference errors.

## [1.1] - 2026-12-13

Public version is two-component: **v1.1** (not 1.1.0). Cargo.toml keeps `1.1.0` only because Cargo requires a patch component; `moro --version` prints `moro v1.1`.

### Added
- **Literal match patterns**: `match` arms can now match integer (including negative, e.g. `-1`), string and boolean literals in all backends (`1 => ...`, `"a" => ...`, `true => ...`). Duplicate literals are a type error; scalar matches still require a wildcard arm for exhaustiveness.

### Changed
- **Version numbering**: releases are now named `v1.1`, `v1.2`, … (two-component) instead of `0.1.0-rc.N`.
- **Release pages**: GitHub release descriptions now contain the Added/Changed/Fixed notes from the matching CHANGELOG section for the tag.

## [0.1.0-rc.6] - 2026-12-13

### Added
- **Literal match patterns**: `match` arms can now match integer (including negative, e.g. `-1`), string and boolean literals in all backends (`1 => ...`, `"a" => ...`, `true => ...`). Duplicate literals are a type error; scalar matches still require a wildcard arm for exhaustiveness.

## [0.1.0-rc.5] - 2026-12-13

### Fixed
- **Interpreter container printing**: strings inside containers now print without quotes, matching the bytecode VM and compiled programs — `Some(seven)`, `[a, b]`, `{k1: v1}`, `Bag { name: hi, n: 3 }` instead of the previous `Some("seven")`, `["a", "b"]`, etc. (visible-output change in `run`/REPL only; bytecode format unchanged v4).

## [0.1.0-rc.4] - 2026-12-13

### Fixed
- **C backend `pow()`**: results computed with a `uint64_t` accumulator and returned as `i64`, matching interpreter/VM wrapping semantics (`pow(2, 62) = 4611686018427387904`, `pow(10, 19)` wraps) — previously truncated to 32 bits (`pow(2, 62)` gave 0 in compiled programs).
- **C backend `min`/`max`/`clamp`/`abs` float semantics**: `fmin`/`fmax` now ignore NaN like Rust (`max(1.0, NaN) = 1`), and `abs(-0.0) = 0` via `fabs`.
- **C backend `args()`**: now strips the `--` separator like interpreter/VM (returns only arguments after `--`, empty if absent).
- **C float printing**: print/to_string buffers widened from 64 to 400 bytes — large/small floats like `1.0e300` (301-digit expansion) and `1.0e-300` are no longer truncated in compiled programs.
- Freeze audit round 4: all probed areas (floats/exponents, string ops, maps in structs, short-circuit side effects, exit codes, CRLF read_line, pow/min/max NaN edges, bcbuild roundtrip, corrupted `.morobc` handling) now match across `run`/`bcrun`/compiled programs.

## [0.1.0-rc.3] - 2026-12-13

Freeze candidate for 1.0 — no new features; bytecode format (v4) and semantics are frozen, only fixes.

### Fixed
- **`clamp()` with `lo > hi` no longer panics the host process** in the interpreter/VM (Rust `i64::clamp` panics on reversed bounds; now uses max-then-min, matching the compiled backend and the float path). `clamp(5, 10, 0)` is `0` everywhere.
- **`abs(i32::MIN)` is consistent**: the interpreter now returns `2147483648` (promoted to i64) instead of wrapping to `-2147483648`, matching the VM and compiled backend.
- **C `replace()` with empty `from`**: compiled programs now insert the replacement at every character boundary (`replace("abc", "", "X")` → `XaXbXcX`), matching the interpreter/VM instead of returning the string unchanged.
- **C `sort()` is stable**: replaced `qsort` with a merge sort, so equal elements (`-0.0`/`+0.0`, duplicates) keep their relative order, matching the interpreter/VM.

### Changed
- Freeze audit round 3: 39 programs (string edges incl. empty-needle replace and unicode boundaries, math builtin edges, nested control flow, `?` propagation, REPL session behaviour, `fmt` idempotence on tricky code) verified across `run`/`bcrun`/compiled programs; the four differences above were fixed. Bytecode format unchanged (v4).

## [0.1.0-rc.2] - 2026-12-13

Freeze candidate for 1.0 — no new features; bytecode format (v4) and semantics are frozen, only fixes.

### Fixed
- **NaN sort order**: `sort` now uses a total order with NaN last, consistently in the interpreter, VM and C backend (previously the compiled backend sorted NaN first; the interpreter/VM left it in place).
- **Substring bounds message in compiled programs**: C `substring()` out-of-bounds panics now include the values — `substring() out of bounds: start=1, len=5, char_len=2` — matching the interpreter/VM text.

### Changed
- Freeze audit round 2: 33 error programs and 17 success edge programs (indexing incl. negative indices, Option/Result unwrap/expect, `?`, overflow, parse errors, unicode) verified identical across `run`/`bcrun`/compiled programs. Negative indices wrap Python-style within range and error identically outside it in every backend. Bytecode format unchanged (v4).

## [0.1.0-rc.1] - 2026-12-13

Freeze candidate for 1.0 — no new features; bytecode format (v4) and semantics are frozen, only fixes.

### Fixed
- **C backend i32 arithmetic promotion**: compiled programs now promote `i32` arithmetic to `i64` in `mv_add`/`mv_sub`/`mv_mul`/`mv_div`/`mv_mod`, matching interpreter/VM semantics (typechecker already typed binary int results as `i64`). Results beyond `i32` range (e.g. a recursive sum of 100000 = 5000050000) no longer wrap modulo 2^32 in native `.exe` builds.

### Changed
- Freeze audit: deep recursion (depth 200000), float formatting edges (NaN/inf/-0.0/shortest repr), i64 numeric edges, and module errors (missing/cyclic/non-pub/duplicate) verified identical across `run`/`bcrun`/compiled programs. Bytecode format unchanged (v4).

## [0.1.0-beta.9] - 2026-12-13

### Added
- **`moro fmt`**: source formatter (4-space indent by brace depth, spacing around operators, `} else {` on one line). `moro fmt <file>` rewrites in place; `moro fmt --check <file>` exits non-zero when formatting is needed (CI-friendly). Comments, string contents and literal forms (`0xFF`, `1_000_000`) are preserved verbatim; formatting is idempotent. Bytecode format unchanged (v4).

## [0.1.0-beta.8] - 2026-12-12

### Added
- **Maps `Map[K, V]`**: associative arrays with `string`/`i32`/`i64` keys — `map_new()` (requires a type annotation: `let mut m: Map[string, i64] = map_new();`), `map_insert`, `map_get`, `map_contains`, `map_remove`, plus `len`/`clone`. Shared-reference semantics in all backends; equality is ordered-pairs. Bytecode format unchanged (v4).
- **`sort`**: in-place sort for `[i64]`/`[f64]`/`[string]` arrays (`let mut xs = [3, 1, 2]; sort(xs);`).
- **`sqrt`**: square root for `i32`/`i64`/`f64`, returns `f64`.
- **Tutorial**: new [`TUTORIAL.md`](./TUTORIAL.md) (Russian) from hello world to modules, Option/Result, maps, files and the REPL, plus `examples/hashmap.moro` and `examples/sort.moro`.

## [0.1.0-beta.7] - 2026-12-12

### Added
- **REPL**: `moro repl` interactive session — expressions print their value, `let` bindings persist, function/struct/impl declarations accumulate, multiline input via brace balancing, `exit`/`quit` to leave.
- **Unicode identifiers**: variables and functions may use non-ASCII names (`let переменная = 5;`).
- **Integer literal forms**: `0xFF`, `0o17`, `0b101` and underscore separators (`1_000_000`).
- **String escapes**: `\0` (NUL) and `\u{HEX}` unicode escapes in strings and f-strings.
- **`loop` sugar**: `loop { ... }` is an infinite loop (desugars to `while true`).
- **String repeat**: `"ab" * 3` and `3 * "ab"` repeat a string (count ≤ 0 gives an empty string) in all backends.
- **Streaming compilation**: `run`/`bcrun`/`build`/`bcbuild`/`check` now scan a source file into a signature skeleton, then parse, typecheck and compile/emit each function body one at a time — the whole-program AST with all bodies is no longer materialized at once. (The REPL keeps its whole-program session path.)

### Fixed
- **C strings with embedded NUL**: length-aware string handling in the C runtime (`mv_string_lit`, clone/print/len/index by byte length), so `len("x\0y")` is 3 in compiled programs too.
- **Unified runtime errors (bytecode format v4)**: `bcrun` runtime errors now carry `path:line:col` positions matching the interpreter (per-instruction span table in `.morobc`), and error texts are identical across `run`/`bcrun`/compiled programs. **Breaking**: `.morobc` files from format v3 and earlier are rejected with `unsupported bytecode version {v} (expected 4)` — regenerate with `moro bcbuild`.
- **Imported struct methods**: calling a method on an imported-module struct value returned from a factory function (`lib.make_counter().get()`) now works in all backends.
- **C string operations with embedded NUL**: trim/split/replace/join/contains/starts_with/ends_with/index_of/substring/char_at/read_file/read_line/parse_int and string comparisons are length-aware in compiled programs; `parse_int("12\0x")` is an error in every backend.
- **Error-path hardening**: internal compiler invariants that could previously panic the host binary are now reported as proper errors.

### Changed
- **Interpreter call overhead**: function/method tables now store `Rc<Function>` instead of cloning the AST on every user-function call (debug depth-50000 `sum` timing within noise: run 4.71s → 4.4s; cloned-AST allocation per call removed).
- **`build` up-to-date skip**: `moro build` skips gcc entirely when the output exe is newer than the main source, all transitive imports, and the compiler binary itself.

## [0.1.0-beta.6] - 2026-12-12

### Added
- **f64 floats**: `let x: f64 = 3.14;` with mixed int/float arithmetic (`1 + 2.5` → `3.5`), comparisons, and `abs`/`min`/`max`/`clamp`/`sign` support. Floats print identically in all backends (Rust-style: `3.0` prints as `3`, `1.0/3.0` as `0.3333333333333333`).
- **`?` operator**: `let n = parse_int(s)?;` unwraps `Ok`/`Some` and early-returns `Err`/`None` from the enclosing function.
- **if as expression**: `let x = if c { 1 } else { 2 };` (else branch required; else-if chains work).
- **String indexing**: `s[i]` returns a one-character string (char semantics, negative indices wrap; strings stay immutable).
- **Dot methods on strings and arrays**: `s.trim()`, `s.split(",")`, `items.len()`, `items.push(v)`, `items.pop()` — the prefix builtin forms keep working too.
- **Shorthand struct init**: `Point { x, y }` fills fields from same-named variables.

### Changed
- **Bytecode format v3**: f64 constants (incl. inf/NaN) serialize as strings in `.morobc`; files from v2 and earlier are rejected with a clear `unsupported bytecode version` error — regenerate with `moro bcbuild`.

### Fixed
- **Block trailing expressions**: a block may now end with a bare expression (no `;`), enabling if-expressions.
- **Shorthand struct literal detection** no longer mistakes blocks for literals (and vice versa).
- **String index assignment error** now explains that strings are immutable.
- **C codegen**: fixed an extra brace in if-expression emission and invalid C emitted for method calls with no candidates.
- **C codegen int literals**: literals outside i32 range now emit `mv_i64(...LL)` instead of truncating via `as i32` (big literals in compiled programs produced garbage).
- **C codegen inf/NaN literals**: `1e999` (inf) now emits `INFINITY` instead of invalid C `inf` (compiled programs failed to build).
- **Lexer integer overflow**: out-of-range integer literals are now a LexError (`integer literal out of range`) instead of silently saturating to i64::MAX.
- **Interpreter `abs(MIN)`**: no longer panics on i64::MIN (wrapping_abs, matching VM/C).
- **C `split("")`**: empty-separator split now matches Rust semantics (`["", chars..., ""]`).
- **Parser trailing commas**: `[1, 2,]` and `f(1,)` now parse (like struct literals).
- **Parser bare return**: `return }` without semicolon now parses.
- **Deep recursion stack overflow**: the interpreter and VM now execute on a big-stack worker thread (with fallback stack sizes, then inline), and compiled programs run user `main` on a 256MiB-stack thread, instead of crashing with a stack overflow. A 20000-deep `sum` recursion now completes in all backends (debug timings: run ~6.6s, bcrun ~2.3s, compiled ~2.5s). Interpreter debug frames are large (~200KB/frame), so extreme depths beyond ~100k may still exceed even an 8GiB stack in debug builds.
- **Interpreter frame size**: split the giant `eval_expr` dispatch (Call/MethodCall/Match/Binary arms) and the builtin dispatch chain into separate `#[inline(never)]` helper methods, shrinking the per-call debug stack frame roughly 3x (from ~227KB to ≲80KB). A 100000-deep `sum` recursion now completes in the interpreter as well (debug: depth 50000 run 12.25s → 4.71s; depth 100000 run timeout → ~10.1s; VM unchanged).
- **Bytecode cache for `bcrun` source runs**: compiled programs are cached in `%TEMP%/moro-cache`, keyed by a hash of the main source (plus BC/compiler version), with every imported module file recorded and re-hashed on lookup. Unchanged sources skip parsing/typechecking/compilation and load the cached `.morobc` directly; any source or module change misses and recompiles. Set `MORO_NO_CACHE=1` to bypass. The interpreter `run` path is unchanged.

## [0.1.0-beta.5] - 2026-12-11

### Fixed
- **Static `self` calls rejected consistently**: `S.get()` where `get` takes `self` is now a type error (`method 'S.get' requires self: call it on an instance`) instead of being accepted by the typechecker and rejected only at runtime. Plain static calls without `self` (e.g. `Item.new(...)`) still work.
- **Clearer push/pop mutability errors**: `push`/`pop` on an immutable array now say so (`push() requires a mutable array: 'a' is immutable (declare it with 'let mut a')`) instead of the misleading "cannot assign to immutable variable".
- **Interpreter arithmetic tags match the typechecker**: binary `+ - * / %` on i32 values now produce i64-tagged results in the interpreter, matching the type checker's inference and the VM (was i32-tagged).
- **Bytecode compiler errors carry the file path**: compiler diagnostics now include the source file name like other backends (previously the path was empty).

### Improved
- **Builtin arity messages show the actual count**: e.g. `abs() expects 1 arg, got 2` — applied to all builtin arity errors in the typechecker.

## [0.1.0-beta.4] - 2026-12-11

### Fixed
- **Strict audit pass — VM hardening**: handcrafted/malformed `.morobc` no longer panics: arity checks for functions and all builtins (`min() expects 2 arguments, got N`), stack underflow on Pop/Dup/Store/Ret, unknown local index, all reported as runtime errors.
- **Wrapping arithmetic everywhere**: integer overflow wraps instead of panicking in debug builds (add/sub/mul/div/mod/neg) across interpreter, VM, structs/arrays.
- **Type-mismatch equality errors**: `1 == "x"` is now an error (`cannot compare i64 and string`) instead of silently `false` in the VM.
- **Negative index parity**: `a[-1]` wraps from the end in all backends (was interpreter-only); out-of-bounds messages report the original index and length.
- **Unknown type names rejected**: struct fields, params, returns, `let` annotations and `impl` targets must name declared types (`unknown struct 'X' (available types: ...)`).
- **Duplicate definitions rejected**: duplicate functions and duplicate methods now error instead of silently overwriting.
- **Builtin shadowing parity**: user functions shadow builtins (`len`, `push`, `print`, ...) consistently in interpreter, bytecode and C backends.

### Improved
- **Readable parser errors**: tokens now print as humans read them (`expected ';' after let binding, got identifier 'print'`) instead of Rust debug forms.
- **Richer error messages**: field/method/index/operand errors name the field, operation and expected types; unknown-variable and moved-value errors hint at fixes; non-exhaustive match names the scrutinee type.

## [0.1.0-beta.3] - 2026-12-11

### Fixed
- **Immutable `self` no longer moves receiver**: calling `obj.get()` (plain `self`) keeps `obj` usable afterwards; only `mut self` methods consume the receiver. Fixed in typecheck + interpreter to match bytecode/C backends.
- **Non-copy field reads**: reading fields like `self.name` / `p.name` now clones (like `clone(field)`) consistently across all backends instead of being rejected in interpreter/typecheck.
- **Clearer errors**: unknown field/method errors list available fields/methods; moved-value errors hint to reassign or `clone()`.

### Added
- **Beta3 coverage/tests**: comprehensive class/struct (`Item.new()`, `self`/`mut self`, field mutation), typed arrays, `for`, `match` Option/Result, f-strings, `split/trim/parse_int` across run/bcrun/build parity.

## [0.1.0-beta.1] - 2026-12-06

### Added
- **Range for-loop**: `for i in start..end { ... }` and inclusive `for i in start..=end { ... }` (i32/i64) with proper `break/continue` semantics across all backends.
- **Compound assignment**: `+=`, `-=`, `*=`, `/=`, `%=` for variables and simple field targets (desugared in parser; indexed targets keep explicit `arr[i] = arr[i] + ...`).

### Fixed
- **C codegen range i32 bug**: range bounds now read both `MV_I32` and `MV_I64` correctly (compiled exe no longer returns zeroed range loops).
- **Compound field assignment safety**: restricted to simple field bases to avoid double evaluation of complex targets.
- **VM hardening** (`34f3d6a`): malformed bytecode now reports RuntimeError on stack underflow / bad const index instead of panic.

## [0.1.0-beta.0] - 2026-12-03 (current / текущее)

### Added / Добавлено
- **GitHub Releases workflow / Релизный workflow GitHub**: tag-triggered (`v*`) release builds for Linux (x86_64), macOS (x86_64), Windows (x64), with downloadable binaries attached to GitHub Releases.
- **CLI utilities / CLI-утилиты** (`4a2d0ac`): `args() -> [string]`, `env_get(name: string) -> Option[string]`, `read_line() -> Result[string, string]`, `exit(code: i32|i64) -> ()`; program args passed via `--` across `run/bcrun/bcbuild/build+exe`.
- **Complex lvalue/index-path targets / Сложные lvalue/index-path цели** (`7199535`): `arr[i].field = ...`, `a.b[i].c = ...`, `arr[i][j] = ...`, `push(arr[i], v)`, `pop(obj.arr[i])`, and nested combinations across runtimes.
- **Nested field/index lvalue targets / Вложенные field/index lvalue цели** (`b1f3950`): `a.b.c = ...`, `a.b.c[i] = ...`, `self.inner...` across runtimes.
- **push/pop on nested field paths / push/pop по вложенным field-path** (`f25b1d2`): `push(a.b.c.items, v)`, `pop(self.inner.items)`.
- **push/pop on simple field targets / push/pop по простым field-target** (`43b0f6b`): `push(obj.field, v)`, `pop(self.field)`.
- **Index assignment on simple field targets / Index-assign по простым field-target** (`47b349b`): `obj.field[i] = ...`, `self.field[i] = ...`; fixed related index-read peek/move issue.
- **ok_or builtin** (`a66e33c`): `ok_or(opt, err) -> Result[T,E]`.
- **to_string builtin** (`989fd1a`): `to_string(i32/i64/bool/string) -> string`, peek/non-moving.
- **panic builtin**: `panic(msg)` across run/bcrun/build backends.
- **assert builtin**: `assert(cond)` / `assert(cond, msg)` across run/bcrun/build backends.
- **Range for-loop / Range-цикл**: `for i in start..end { ... }` and inclusive `for i in start..=end { ... }` (i32/i64) with proper `break/continue` semantics across all backends.
- **Compound assignment / Составное присваивание**: `+=`, `-=`, `*=`, `/=`, `%=` for variables and simple field targets (desugared in parser; indexed targets keep explicit `arr[i] = arr[i] + ...`).
- **Block comments / Блочные комментарии** (`b180804`): `/* ... */`, including comment-aware parsing inside f-string `{expr}`.
- **Modulo and short-circuit bool ops / Modulo и короткозамкнутые bool-операторы** (`d94a8fd`): `%`, `&&`, `||` across runtimes.
- **for-in loops / for-in циклы** (`0b47d81`): `for x in arr { ... }` with `break/continue`, across runtimes.
- **File I/O builtins / Встроенные функции File I/O** (`5e74bad`): `read_file`, `write_file`, `file_exists`.
- **String interpolation / Интерполяция строк** (`e6b0e7a`): `f"..."` with `{expr}`, `{{}}` escaping, MVP type support `i32/i64/bool/string`.

### Changed / Изменено
- **Beta marking / Пометка beta** (`7fc9859`): CLI/version/docs marked as `v0.1.0-beta.0` beta with limitations warning.
- **Bilingual docs / Двуязычная документация** (`fd10d9c`): `README.md` and `SPEC.md` rewritten as RU/EN.
- **Release polish / Релизная полировка** (`18b1e7b`): CLI `--help/--version`, README/SPEC, MIT license, examples, CI workflow, Cargo metadata.
- **CLI/build polish** (`dbec623`, `94e4a1d`): deep eq/ordering parity, C UTF-8 `len`, clearer assign-target errors, `-std=gnu11`/gcc requirement docs, impl unknown-target rejection.

### Fixed / Исправлено
- **VM hardening / Укрепление VM** (`34f3d6a`): malformed bytecode now reports RuntimeError on stack underflow / bad const index instead of panic.
- **unwrap/expect Err formatting in C exe** (`4903e66`): C exe now formats `Err(value)` in unwrap/expect messages; tightened module method visibility.
- **Bytecode/module/type/runtime parity fixes** (`dde4a64`, `41b7af6`, etc.): module method self-type qualification, index assign store-back, bytecode/runtime behavior alignment.

## [0.1.0-dev] - 2026-12-02 (initial development / начальная разработка)

### Added / Добавлено
- **Initial MVP** (`15a12f9`): lexer, parser, typecheck, interpreter, move checks, `break/continue`, tests.
- **Runtime spans** (`dd94941`): runtime error diagnostics with spans.
- **Arrays** (`d19006d`): `[T]`, indexing, index-assign, bounds checks, `len`.
- **Structs** (`2d27b5e`): struct defs/literals, field access/assign, move semantics.
- **Option/Result + match** (`b7dd0e3`): `Option[T]`, `Result[T,E]`, `match` statement, exhaustiveness, move-safe pattern bindings.
- **MVP polish** (`eb477be`): `clone/push/pop`, print peek, copy Option/Result, docs.
- **Match expressions and helpers** (`e30c734`): match expression, `is_some/is_none/is_ok/is_err/unwrap_or`.
- **Imports/modules + class/impl/self v1** (`9b69f54`): `import ... as ...`, `pub`, `class/impl`, methods, explicit `mut self` v1 pattern.
- **Native build** (`f5144c8`): `moro build` via C codegen + MinGW gcc.
- **Bytecode VM** (`a6c309a`, `41b7af6`, `63dcf71`): `bcrun`, Option/Result/match/builtins, `pop`, structs/fields/methods/class/impl/self v1.
- **.morobc + module support in bcrun** (`dde4a64`): `bcbuild`, `bcrun file.morobc`, module/import support in bytecode path.
- **Parity harness** (`978102a`, `a3abd06`, `2778413`, `c9548cf`): run/bcrun/bcbuild+bcrun/build+exe parity tests, runtime-error parity, compile-error parity, versioned morobc.
- **unwrap/expect** (`961e699`): `unwrap()` and `expect(msg)` for Option/Result across runtimes.

## Notes / Примечания
- Moro is an **experimental beta MVP**. APIs, semantics, and diagnostics may change.
- Moro — **экспериментальный beta MVP**. API, семантика и диагностика могут меняться.
- Runtime parity is tested by harness, but exact diagnostic formatting may differ in some cases.
- Паритет рантаймов проверяется harness-тестами, но точный формат диагностики в некоторых случаях может отличаться.
