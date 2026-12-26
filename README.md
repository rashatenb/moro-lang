# Moro / Моро

> 🇷🇺 Русский — сверху | 🇬🇧 English — below

---

## Русский

**Moro** — маленький экспериментальный язык программирования с простым синтаксисом и практической memory-safety моделью.  
Файлы исходников используют расширение `.moro`.

> Статус: **2.0**. Ядро стабильно: интерпретатор, VM и C-бэкенд ведут себя одинаково (parity-тесты). Подходит для экспериментов, обучения и небольших программ; для критичных production-систем язык ещё экспериментален — см. ограничения ниже.

### Возможности

- **Memory-safety MVP**: нет `null`, нет `unsafe`, нет ручного управления памятью
- **Move semantics** для non-copy значений (`string`, `[T]`, struct/class, non-copy `Option/Result`)
- **Явная мутабельность**: `let` по умолчанию, `let mut` для изменений
- **Option/Result + match**: `Some/None/Ok/Err`, исчерпывающий `match` (в т.ч. guard-условия вида `pattern if условие => ...`), statement и expression формы
- **Интерполяция строк**: `f"hello {name}, n={n}"`
- **File I/O + CLI MVP**: `read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`
- **String helpers**: `contains`, `starts_with`, `ends_with`, `trim`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`
- **Карты и сортировка**: `Map[K, V]` (`map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`), `sort`, математика (`sqrt`, `pow`, `clamp`, …). Полный учебник — [`TUTORIAL.md`](./TUTORIAL.md), на английском — [`TUTORIAL_EN.md`](./TUTORIAL_EN.md)
- **Дженерики**: параметры типов у структур, enum'ов и функций (`Pair<T, U>`, `Choice<T>`), проверка и вывод аргументов типов — см. §14 туториала. Замыкания (`fn(x) -> T { ... }` литералы) — §13.
- **Модули**: `import "file.moro" as alias;`, `pub` API, квалифицированные вызовы/типы
- **Class/impl/self v1**: методы с явным паттерном `mut self -> Self` (`c = c.inc();`)
- **Traits v1**: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` — реализация обязана быть полной и сигнатур-эквивалентной
- **3 режима выполнения**:
  - `moro run` — AST-интерпретатор
  - `moro bcrun` — bytecode VM (без gcc)
  - `moro build` — нативный `.exe` через C codegen + `gcc`

### Установка / сборка

Moro написан на Rust.

```bash
# из корня репозитория
cargo build --release

# запуск CLI через cargo
cargo run -- --help
```

Бинарник: `target/release/moro` (или `moro.exe` на Windows).

Также готовые сборки можно скачать со страницы [Releases](https://github.com/rashatenb/moro-lang/releases).

### CLI

```bash
moro run <file.moro>                # Запуск через интерпретатор
moro check <file.moro>              # Парсинг + typecheck
moro build <file.moro> [-o out]     # Сборка нативного exe (C + gcc)
moro bcrun <file.moro|file.morobc>  # Запуск bytecode VM (без gcc)
moro bcbuild <file.moro> [-o out]   # Компиляция в .morobc
moro --help
moro --version
```

> Для `moro build` нужен `gcc` в `PATH` (на Windows подойдёт MinGW). C-бэкенд использует GNU C расширения, поэтому нужен gcc/совместимый GNU C компилятор.

### Быстрый пример

```moro
fn main() {
    print("Hello from Moro!");
    let x: i32 = 2;
    let y: i32 = 3;
    print(x + y);
}
```

Запуск:

```bash
cargo run -- run examples/hello.moro
cargo run -- bcrun examples/hello.moro
cargo run -- build examples/hello.moro -o hello.exe
```

### Обзор языка

#### Типы

- Скаляры: `i32`, `i64`, `bool`, `string`
- Массивы: `[T]`
- Структуры/классы: `struct`, `class`, `impl`
- Option/Result: `Option[T]`, `Result[T, E]`
- Интерполяция строк: `f"hello {name}, n={n}"` (выражения i32/i64/bool/string)

#### Управление потоком

- `if / else`
- `while`, `for x in arr {}`, `for i in 0..n {}` / `0..=n` (ranges), `break`, `continue`
- Operators: `+ - * / %`, comparisons, `&&` `||` (short-circuit), `!`, `-`
- Compound assignment: `+=`, `-=`, `*=`, `/=`, `%=` (for variables and fields)
- `return`
- `match` (statement и expression) с проверкой исчерпываемости

#### Комментарии

- `// комментарий до конца строки`
- `/* блочный комментарий */` (блочные комментарии могут быть вложенными)
- плавающие литералы вида `.5` допустимы

#### Встроенные функции

`print`, `len`, `clone`, `to_string`, `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `assert`, `panic`, `push`, `pop`,  
`read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`,  
`contains`, `starts_with`, `ends_with`, `trim`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`,  
`Some`, `None`, `Ok`, `Err`,  
`is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`

#### Модули

```moro
import "math.moro" as math;

fn main() {
    print(math.add(2, 3));
}
```

#### OOP-lite (self v1)

Moro поддерживает методы `class`/`impl` с явным обновлением self:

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

### Модель безопасности (MVP)

- Нет `unsafe`, ручного `free`, `null`
- `let` immutable по умолчанию; мутация только через `let mut`
- Non-copy значения перемещаются; use-after-move отклоняется (консервативный static check + runtime safeguards)
- `Option/Result` copy, если их внутренние типы copy
- Границы массивов проверяются в runtime
- Диагностики по возможности содержат span (`file:line:col`)

### Примеры

См. [`examples/`](./examples):

- `hello.moro` — базовый пример
- `structs.moro` — struct, мутация полей, clone
- `option_result.moro` — Option/Result/match
- `class.moro` — class-методы и self-v1 паттерн
- `string_interpolation.moro` - f-строки
- `file_io.moro` - чтение/запись/file_exists
- `hashmap.moro` — Map[K, V]: вставка, get, remove, clone
- `sort.moro` — sort на месте, sqrt
- `modules/` — импорты, функции модулей, struct/методы модулей
- [`TUTORIAL.md`](./TUTORIAL.md) — полный учебник на русском
- [`TUTORIAL_EN.md`](./TUTORIAL_EN.md) — полный учебник на английском

### Структура проекта

- `src/` — lexer, parser, typecheck, interpreter, bytecode VM, C codegen, CLI
- `tests/` — unit/integration/parity тесты
- `examples/` — примеры `.moro`
- `SPEC.md` — черновик спецификации

### Тесты

```bash
cargo test -q
```

В наборе есть **parity harness**: проверяет одинаковое поведение между `run`, `bcrun`, `bcbuild+.morobc` и `build+exe` (если доступен `gcc`).

### Ограничения

Moro 2.0. Текущие ограничения (скоуп языка):

- Нет borrow checker / references / lifetimes (`&`, `&mut`)
- Traits: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` — реализация обязана быть полной и сигнатур-эквивалентной; generic traits: `trait Box<T> { ... }` + `impl Box<i64> for Type { ... }`
- Наследование: `struct`/`class Child(Base1, Base2) { ... }` — поля и методы баз копируются в производный тип (метод можно переопределить при той же сигнатуре)
- `push/pop`, field-assign и index-assign поддерживают mutable идентификатор, field-path и index-path (включая вложенные комбинации вроде `arr[i].field = ...`, `a.b[i].c = ...`, `arr[i][j] = ...`, `push(arr[i], v)`, `pop(obj.arr[i])`); совсем экзотические/производные lvalue могут быть ещё ограничены
- Ветки `match`-expression — выражения или блоки `{ ... }`
- `.morobc` — бинарный формат v11 (magic `MOROBC` + версия + bincode); старые JSON-файлы той же версии ещё читаются, чужие версии отклоняются с ошибкой
- Видимость/edge cases модулей ещё дорабатываются
- Проверка C-runtime на утечки: ASan/UBSan в MinGW недоступны (нет libasan/libubsan); вместо этого сгенерированный C примеров аудитится `gcc -Wall -Wextra -fanalyzer`, OOM идёт через checked-обёртки `mv_xmalloc`/`mv_xcalloc`/`mv_xrealloc`/`mv_xstrdup` (RuntimeError: out of memory)
- Экспериментальный язык: для критичных production-систем используйте с осторожностью

### История изменений

См. [CHANGELOG.md](./CHANGELOG.md) — полная история от первой версии до текущего актуального состояния.

### Лицензия

[MIT](./LICENSE)

---

## English

**Moro** is a small, experimental programming language focused on **simple syntax** and **practical memory safety**.  
Source files use the `.moro` extension.

> Status: **2.0**. The core is stable: interpreter, VM and C backend behave identically (parity tests). Suitable for experiments, learning and small programs; for critical production systems the language is still experimental — see limitations below.

### Highlights

- **Memory-safety MVP**: no `null`, no `unsafe`, no manual memory management
- **Move semantics** for non-copy values (`string`, `[T]`, structs, non-copy `Option/Result`)
- **Explicit mutability**: `let` by default, `let mut` for mutation
- **Option/Result + match**: `Some/None/Ok/Err`, exhaustive `match` (including guard conditions like `pattern if condition => ...`), statement and expression forms
- **String interpolation**: `f"hello {name}, n={n}"`
- **File I/O + CLI MVP**: `read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`
- **String helpers**: `contains`, `starts_with`, `ends_with`, `trim`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`
- **Maps and sorting**: `Map[K, V]` (`map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`), `sort`, math (`sqrt`, `pow`, `clamp`, …). Full tutorial — [`TUTORIAL.md`](./TUTORIAL.md), in English — [`TUTORIAL_EN.md`](./TUTORIAL_EN.md)
- **Generics**: type parameters on structs, enums and functions (`Pair<T, U>`, `Choice<T>`), typechecking and type-argument inference — see §14 of the tutorial. Closures (`fn(x) -> T { ... }` literals) — §13.
- **Modules**: `import "file.moro" as alias;`, `pub` API, qualified calls/types
- **Class/impl/self v1**: methods with explicit `mut self -> Self` update pattern (`c = c.inc();`)
- **Traits v1**: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` — implementation must be complete and signature-exact
- **Three execution modes**:
  - `moro run` — AST interpreter
  - `moro bcrun` — bytecode VM (no gcc)
  - `moro build` — native `.exe` via C codegen + `gcc`

### Install / Build

Moro is implemented in Rust.

```bash
# from the repository root
cargo build --release

# run the CLI through cargo
cargo run -- --help
```

The compiled binary will be at `target/release/moro` (or `moro.exe` on Windows).

Prebuilt binaries are also available on the [Releases](https://github.com/rashatenb/moro-lang/releases) page.

### CLI

```bash
moro run <file.moro>                # Run with interpreter
moro check <file.moro>              # Parse + typecheck
moro build <file.moro> [-o out]     # Build native exe via C + gcc
moro bcrun <file.moro|file.morobc>  # Run bytecode VM (no gcc)
moro bcbuild <file.moro> [-o out]   # Compile to .morobc bytecode
moro --help
moro --version
```

> `moro build` requires `gcc` in `PATH` (MinGW on Windows works). The C backend uses GNU C extensions, so gcc/GNU-compatible C compiler is required.

### Quick Example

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

### Language Overview

#### Types

- Scalars: `i32`, `i64`, `bool`, `string`
- Arrays: `[T]`
- Structs/classes: `struct`, `class`, `impl`
- Option/Result: `Option[T]`, `Result[T, E]`
- String interpolation: `f"hello {name}, n={n}"` (i32/i64/bool/string expressions)

#### Control Flow

- `if / else`
- `while`, `for x in arr {}`, `break`, `continue`
- `return`
- `match` (statement and expression) with exhaustiveness checks

#### Comments

- `// line comment`
- `/* block comment */` (block comments may be nested)
- leading-dot float literals like `.5` are allowed

#### Builtins

`print`, `len`, `clone`, `to_string`, `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `assert`, `panic`, `push`, `pop`,  
`read_file`, `write_file`, `file_exists`, `args`, `env_get`, `read_line`, `exit`,  
`contains`, `starts_with`, `ends_with`, `trim`, `replace`, `split`, `join`, `char_at`, `substring`, `index_of`, `parse_int`,  
`Some`, `None`, `Ok`, `Err`,  
`is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`, `ok_or`, `unwrap`, `expect`

#### Modules

```moro
import "math.moro" as math;

fn main() {
    print(math.add(2, 3));
}
```

#### OOP-lite (self v1)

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

### Safety Model (MVP)

- No `unsafe`, no manual free, no null
- `let` is immutable by default; mutation requires `let mut`
- Non-copy values move; use-after-move is rejected (conservative static check + runtime safeguards)
- `Option/Result` are copy when their inner types are copy
- Array bounds are checked at runtime
- Diagnostics include spans where available

### Examples

See [`examples/`](./examples):

- `hello.moro` — basics
- `structs.moro` — structs, field mutation, clone
- `option_result.moro` — Option/Result/match
- `class.moro` — class methods and self-v1 pattern
- `string_interpolation.moro` - f-строки
- `file_io.moro` - чтение/запись/file_exists
- `hashmap.moro` — Map[K, V]: insert, get, remove, clone
- `sort.moro` — in-place sort, sqrt
- `modules/` — imports, module functions, module structs/methods
- [`TUTORIAL.md`](./TUTORIAL.md) — full tutorial (Russian)
- [`TUTORIAL_EN.md`](./TUTORIAL_EN.md) — full tutorial (English)

### Project Structure

- `src/` — lexer, parser, typecheck, interpreter, bytecode VM, C codegen, CLI
- `tests/` — unit/integration/parity tests
- `examples/` — sample `.moro` programs
- `SPEC.md` — draft language spec

### Testing

```bash
cargo test -q
```

The test suite includes a **parity harness** that checks equivalent behavior across `run`, `bcrun`, `bcbuild+ .morobc`, and `build+exe` (when `gcc` is available).

### Limitations

Moro 2.0. Current limitations (language scope) include:

- No borrow checker / references / lifetimes (`&`, `&mut`)
- Traits: `trait T { fn f(self); }` + `impl T for Type { fn f(self) { ... } }` — implementation must be complete and signature-exact; generic traits: `trait Box<T> { ... }` + `impl Box<i64> for Type { ... }`
- Inheritance: `struct`/`class Child(Base1, Base2) { ... }` — base fields and methods are copied into the derived type (a method can be overridden with the same signature)
- `push/pop`, field assignment, and index assignment support mutable identifiers, field paths, and index paths (including nested combinations like `arr[i].field = ...`, `a.b[i].c = ...`, `arr[i][j] = ...`, `push(arr[i], v)`, `pop(obj.arr[i])`); very exotic/derived lvalues may still be limited
- `match` expression arms are expressions or blocks `{ ... }`
- `.morobc` — binary format v11 (magic `MOROBC` + version + bincode); legacy JSON files of the same version are still readable, foreign versions are rejected with an error
- Module visibility/edge cases are still being hardened
- C runtime leak checks: ASan/UBSan are unavailable in MinGW (no libasan); instead, the generated C of the examples is audited with `gcc -Wall -Wextra -fanalyzer`, and OOM goes through checked `mv_xmalloc`/`mv_xcalloc`/`mv_xrealloc`/`mv_xstrdup` wrappers (RuntimeError: out of memory)
- Experimental language: use with caution in critical production systems

### Changelog

See [CHANGELOG.md](./CHANGELOG.md) for the full history from the first version to the latest current state.

### License

[MIT](./LICENSE)
