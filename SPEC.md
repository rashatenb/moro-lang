# Moro Language Spec (Draft) / Спецификация языка Moro (черновик)

> 🇷🇺 Русский — сверху | 🇬🇧 English — below  
> This document describes current beta/MVP behavior. / Этот документ описывает текущее поведение beta/MVP.

---



## Comments

- // ... line comment
- /* ... */ block comment

## Комментарии

- // ... — комментарий до конца строки
- /* ... */ — блочный комментарий

## Русский

### 1. Принципы

- **Safety first**: безопасное поведение памяти по умолчанию.
- **Explicit over magic**: мутабельность и типы явные там, где это важно.
- **Простой синтаксис**: читаемый и компактный.
- **No footguns by default**: в safe-коде нет `null`, `unsafe`, ручного управления памятью.

### 2. Модель памяти (MVP)

Moro использует практическую ownership/move модель, вдохновлённую Rust, но проще:

- **Ownership**: у значений есть понятный владелец.
- **Move semantics**: non-copy значения (`string`, `[T]`, `struct/class`, non-copy `Option/Result`) перемещаются.
- **Copy-типы**: `i32`, `i64`, `bool` копируются. `Option/Result` copy, если их внутренние типы copy.
- **Mutability**: `let` — immutable, `let mut` — mutable.
- **Нет GC как основной модели**: runtime управляет значениями детерминированно (interpreter/VM используют host/runtime управление; C backend использует RC heap-объекты).
- **Нет manual free / нет null**.

#### Текущие проверки безопасности

- Консервативные статические проверки move/use-after-move
- **Moro Checker (этап 1)**: ownership-анализ при компиляции — use-after-move отклоняется во всех бэкендах, включая перенос состояния «moved» через итерации цикла (loop fixpoint: значение, перемещённое в теле цикла и не пересозданное присвоением, нельзя использовать на следующей итерации)
- **Moro Checker (этап 2)**: автоматические read-only заимствования — чекер выводит по телам функций/методов, какие параметры только читаются; вызов с таким аргументом не перемещает переменную вызывающего (её можно использовать дальше, повторно и в цикле). Параметры, которые мутируются, возвращаются, сохраняются в агрегаты или передаются в потребляющие вызовы, по-прежнему перемещаются. Явных ссылок (`&T`) в языке нет — заимствование только выводится чекером.
- Runtime bounds-check для индексации массивов
- Runtime диагностики для некорректных операций (деление на ноль, `unwrap/expect` ошибки и т.д.)

#### Пока не реализовано

- Полноценный Rust-style borrow checker
- Ссылки/lifetimes (`&T`, `&mut T`)
- `unsafe`

### 3. Синтаксис

#### 3.1 Функции

```moro
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() {
    print(add(2, 3));
}
```

#### 3.2 Переменные

```moro
let x: i32 = 10;
let mut y = 20;
y = y + 1;
```

#### 3.3 Типы

Реализованные MVP-типы:

- `i32`, `i64`, `bool`, `string`
- Массивы: `[T]`
- Struct: `struct Name { field: Type, ... }` (с наследованием: `struct Name(Base1, Base2) { ... }`)
- Class/impl методы: `class`, `impl`
- `Option[T]`, `Result[T, E]`
- Traits: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` (реализация обязана быть полной и сигнатур-эквивалентной; generic traits: `trait Box<T> { ... }` + `impl Box<i64> for Type { ... }`)
- Квалифицированные типы модулей: `math.Point`
- Интерполяция строк: `f"..."` с `{expr}` для `i32/i64/bool/string`

#### 3.4 Struct, Class, Impl

```moro
struct Point { x: i32, y: i32 }

class Counter {
    value: i32,
    fn new(v: i32) -> Counter { return Counter { value: v }; }
    fn inc(mut self) -> Counter { self.value = self.value + 1; return self; }
}
```

MVP-модель методов — **self v1**: мутирующие методы принимают `mut self` и возвращают обновлённый `Self`; на вызове нужно переприсвоить: `c = c.inc();`

Наследование (2.0): `struct`/`class Child(Base1, Base2) { ... }` — поля базы (рекурсивно, в указанном порядке) идут перед своими, литерал и pattern обязаны включать все поля; методы базы (тела из struct/class) копируются с `self` производного типа. Свой метод переопределяет унаследованный только при совпадающей сигнатуре. Дубли поля (своё или от двух баз, включая diamond), метод от двух баз без переопределения, цикл баз, неизвестная база и несовпадение type-параметров базы и производного — compile error. Методы из `impl`-блоков базы не наследуются.

#### 3.5 Управление потоком

```moro
if x > 0 { print("pos"); } else { print("neg"); }

while y > 0 {
    y = y - 1;
    break;
    continue;
}

for x in [1, 2, 3] {
    print(x);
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

- `match` statement поддерживает block-ветки.
- `match` expression поддерживает expression-ветки и block-ветки.
- `Option` match должен быть исчерпывающим (`Some`+`None` или `_`); `Result` (`Ok`+`Err` или `_`).

#### 3.6 Option/Result

```moro
let a: Option[i32] = Some(5);
let b: Option[i32] = None;
let r: Result[i32, string] = Ok(1);
let e: Result[i32, string] = Err("fail");
```

Хелперы: `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`.

#### 3.7 Модули

```moro
import "math.moro" as math;

fn main() {
    print(math.add(1, 2));
    let p = math.Point { x: 1, y: 2 };
}
```

- Файловые импорты с alias.
- `pub` управляет видимостью API модуля: приватные функции/типы недоступны снаружи (`undefined function 'alias::name'` / `unknown struct 'alias::Type'`).
- Публичная функция может возвращать значение приватного типа как непрозрачное: его можно передать обратно в функции модуля и сматчить по `_`, но нельзя именовать тип, конструировать его или читать поля снаружи.
- Циклические импорты — ошибка компиляции (`cyclic import`) во всех бэкендах.
- Квалифицированные вызовы/типы: `alias.fn(...)`, `alias.Type { ... }`.

#### 3.8 Builtins

`print`, `len`, `clone`, `to_string`, `push`, `pop`,  
`read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`, `contains`, `starts_with`, `ends_with`, `trim`, `to_upper`, `to_lower`, `repeat`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`,  
`Some`, `None`, `Ok`, `Err`, `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`, `panic`, `assert`, `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`, `sort`, `sqrt`, `parse_float`, `is_empty`, `map_keys`, `map_values`, `reverse`.

Примечания:
- `print/len/clone/to_string/is_*` используют peek-семантику (обычно не мувают source ident/field/index).
- `to_string(x)` поддерживает `i32/i64/bool/string` и возвращает `string`.
- `push/pop` (и `sort`/`reverse`, `map_insert`) поддерживают mutable place-пути: идентификатор, field-path и index-path, включая вложенные комбинации (`push(a[0].xs, v)`, `pop(p.xs)`, `sort(a[0])`, `a[i].push(v)`).
- Присваивание по индексу/полю поддерживает place-пути любой вложенности (`arr[i] = ...`, `a[i].field = ...`, `obj.arr[i][j] = ...`); производные цели (результат вызова) — ошибка компиляции.
- `pop` возвращает `Option[T]`.
- `read_file(path: string) -> Result[string, string]`, `write_file(path: string, content: string) -> Result[bool, string]`, `file_exists(path: string) -> bool`.
- `args() -> [string]`, `env_get(name: string) -> Option[string]`, `read_line() -> Result[string, string]`, `exit(code: i32|i64) -> ()`.
- `to_upper(s: string) -> string`, `to_lower(s: string) -> string` (Unicode case mapping), `repeat(s: string, n: i32|i64) -> string` (отрицательный `n` — runtime error).

### 4. Режимы выполнения

- `moro run` — AST-интерпретатор
- `moro check` — парсинг + typecheck
- `moro bcrun` — bytecode VM (in-memory compile или `.morobc`)
- `moro bcbuild` — генерация `.morobc` (бинарный формат v11: magic `MOROBC` + версия + bincode; legacy JSON ещё читается)
- `moro build` — нативный исполняемый файл через C codegen + `gcc` (требуются GNU C расширения; используется `-std=gnu11`)

Parity-тесты проверяют поведение рантаймов там, где это применимо.

### 5. Диагностика

Ошибки содержат тип и сообщение; runtime-ошибки включают source span (`file:line:col`). Текст, спаны и коды возврата runtime/compile ошибок одинаковы во всех бэкендах (интерпретатор, VM, C) и зафиксированы parity-тестами.

### 6. Известные ограничения / будущее

- Borrow checker/references/lifetimes
- Более общие lvalue: `push/pop`, field-assign и index-assign поддерживают mutable ident, field-path и index-path (включая вложенные комбинации `arr[i].field = ...`, `a.b[i].c = ...`, `arr[i][j] = ...`, `push(arr[i], v)`); совсем экзотические/производные lvalue могут быть ещё ограничены
- Более богатая модульная система (пакеты, edge cases видимости, коллизии)
- Стандартная библиотека, I/O, FFI, tooling

---

## English

### 1. Principles

- **Safety first**: safe memory behavior by default.
- **Explicit over magic**: mutability and types are explicit where needed.
- **Simple syntax**: readable and small.
- **No footguns by default**: no `null`, no `unsafe`, no manual memory management in safe code.

### 2. Memory Model (MVP)

Moro uses a practical ownership/move model inspired by Rust, but simpler:

- **Ownership**: values have clear ownership.
- **Move semantics**: non-copy values (`string`, `[T]`, `struct/class`, non-copy `Option/Result`) move.
- **Copy types**: scalar values like `i32`, `i64`, `bool` are copy. `Option/Result` are copy when inner types are copy.
- **Mutability**: `let` is immutable, `let mut` is mutable.
- **No GC as core model**: runtime manages values deterministically (interpreter/VM use host/runtime management; C backend uses RC heap objects).
- **No manual free / no null**.

#### Current safety checks

- Conservative static move/use-after-move checks
- **Moro Checker (stage 1)**: compile-time ownership analysis — use-after-move is rejected in every backend, including `moved` state flowing through loop iterations (loop fixpoint: a value moved inside a loop body and not re-created by assignment cannot be used on the next iteration).
- **Moro Checker (stage 2)**: automatic read-only borrows — the checker infers from function/method bodies which parameters are only read; calling with such an argument does not move the caller's variable (it stays usable afterwards, repeatedly and across loop iterations). Parameters that are mutated, returned, stored into aggregates, or passed to consuming calls still move. The language has no explicit references (`&T`) — the borrow is inferred by the checker only.
- Runtime bounds checks for array indexing
- Runtime diagnostics for invalid operations (division by zero, unwrap/expect failures, etc.)

#### Not implemented yet

- Full Rust-style borrow checker
- References/lifetimes (`&T`, `&mut T`)
- Unsafe code

### 3. Syntax

#### 3.1 Functions

```moro
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() {
    print(add(2, 3));
}
```

#### 3.2 Variables

```moro
let x: i32 = 10;
let mut y = 20;
y = y + 1;
```

#### 3.3 Types

Implemented MVP types:

- `i32`, `i64`, `bool`, `string`
- Arrays: `[T]`
- Structs: `struct Name { field: Type, ... }` (with inheritance: `struct Name(Base1, Base2) { ... }`)
- Classes/impl methods: `class`, `impl`
- `Option[T]`, `Result[T, E]`
- Traits: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` (implementation must be complete and signature-exact; generic traits: `trait Box<T> { ... }` + `impl Box<i64> for Type { ... }`)
- Qualified module types: `math.Point`
- String interpolation: `f"..."` with `{expr}` for `i32/i64/bool/string`

#### 3.4 Structs, Classes, Impl

```moro
struct Point { x: i32, y: i32 }

class Counter {
    value: i32,
    fn new(v: i32) -> Counter { return Counter { value: v }; }
    fn inc(mut self) -> Counter { self.value = self.value + 1; return self; }
}
```

MVP method model is **self v1**: mutating methods take `mut self` and return updated `Self`; call sites reassign: `c = c.inc();`

Inheritance (2.0): `struct`/`class Child(Base1, Base2) { ... }` — base fields (recursively, in listed order) come before own fields; literals and patterns must include all fields. Methods declared in a base body are copied with the derived `self` type. An own method overrides an inherited one only with a matching signature. Duplicate fields (own vs inherited or from two bases, including diamonds), a method inherited from two bases without an override, cyclic bases, unknown bases, and mismatched base/derived type parameters are compile errors. Methods from base `impl` blocks are not inherited.

#### 3.5 Control Flow

```moro
if x > 0 { print("pos"); } else { print("neg"); }

while y > 0 {
    y = y - 1;
    break;
    continue;
}

for x in [1, 2, 3] {
    print(x);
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
- `match` expression supports expression arms and block arms.
- `Option` matches must be exhaustive (`Some`+`None` or `_`); `Result` (`Ok`+`Err` or `_`).

#### 3.6 Option/Result

```moro
let a: Option[i32] = Some(5);
let b: Option[i32] = None;
let r: Result[i32, string] = Ok(1);
let e: Result[i32, string] = Err("fail");
```

Helpers: `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`.

#### 3.7 Modules

```moro
import "math.moro" as math;

fn main() {
    print(math.add(1, 2));
    let p = math.Point { x: 1, y: 2 };
}
```

- File-based imports with alias.
- `pub` controls module API visibility: private functions/types are invisible outside (`undefined function 'alias::name'` / `unknown struct 'alias::Type'`).
- A public function may return a value of a private type as opaque: it can be passed back into module functions and matched with `_`, but the type cannot be named, constructed, or field-accessed from outside.
- Cyclic imports are a compile error (`cyclic import`) in every backend.
- Qualified calls/types: `alias.fn(...)`, `alias.Type { ... }`.

#### 3.8 Builtins

`print`, `len`, `clone`, `to_string`, `push`, `pop`,  
`read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`, `contains`, `starts_with`, `ends_with`, `trim`, `to_upper`, `to_lower`, `repeat`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`,  
`Some`, `None`, `Ok`, `Err`, `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`, `panic`, `assert`, `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`, `sort`, `sqrt`, `parse_float`, `is_empty`, `map_keys`, `map_values`, `reverse`.

Notes:
- `print/len/clone/to_string/is_*` use peek semantics (do not move source ident/field/index in normal use).
- `to_string(x)` supports `i32/i64/bool/string` and returns `string`.
- `push/pop` (and `sort`/`reverse`, `map_insert`) support mutable place paths: identifiers, field paths and index paths, including nested combinations (`push(a[0].xs, v)`, `pop(p.xs)`, `sort(a[0])`, `a[i].push(v)`).
- Index/field assignment supports place paths of any nesting (`arr[i] = ...`, `a[i].field = ...`, `obj.arr[i][j] = ...`); derived targets (call results) are a compile error.
- `pop` returns `Option[T]`.
- `read_file(path: string) -> Result[string, string]`, `write_file(path: string, content: string) -> Result[bool, string]`, `file_exists(path: string) -> bool`.
- `args() -> [string]`, `env_get(name: string) -> Option[string]`, `read_line() -> Result[string, string]`, `exit(code: i32|i64) -> ()`.
- `to_upper(s: string) -> string`, `to_lower(s: string) -> string` (Unicode case mapping), `repeat(s: string, n: i32|i64) -> string` (negative `n` is a runtime error).

### 4. Execution Modes

- `moro run` — AST interpreter
- `moro check` — parse + typecheck
- `moro bcrun` — bytecode VM (in-memory compile or `.morobc`)
- `moro bcbuild` — emit `.morobc` (binary format v11: `MOROBC` magic + version + bincode; legacy JSON still readable)
- `moro build` — native executable via C codegen + `gcc` (requires GNU C extensions; uses `-std=gnu11`)

Parity tests cover behavior across runtimes where applicable.

### 5. Diagnostics

Errors include kind and message; runtime errors include a source span (`file:line:col`). Runtime/compile error text, spans and exit codes are identical across all backends (interpreter, VM, C) and locked in by parity tests.

### 6. Known Limitations / Future Work

- Borrow checker/references/lifetimes
- More general lvalues: `push/pop`, field assignment, and index assignment support mutable ident, field paths, and index paths (including nested combinations like `arr[i].field = ...`, `a.b[i].c = ...`, `arr[i][j] = ...`, `push(arr[i], v)`); very exotic/derived lvalues may still be limited
- Richer module system (packages, visibility edge cases, collisions)
- Standard library, I/O, FFI, tooling
