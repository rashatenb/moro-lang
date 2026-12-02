# Moro Lang

**Moro** — экспериментальный язык программирования с простым синтаксисом и практической моделью safety-памяти.  
Файлы исходников: `.moro`.

## Статус

MVP/прототип на Rust. Есть три режима выполнения:

- `moro run` — AST-интерпретатор
- `moro bcrun` — bytecode VM (без gcc)
- `moro build` — нативный `.exe` через C codegen + `gcc` (MinGW)

Также:

- `moro check` — парсинг + typecheck
- `moro bcbuild` — компиляция в `.morobc`
- `moro bcrun file.morobc` — запуск байткода

## Быстрый старт

```bash
# интерпретатор
cargo run -- run examples/hello.moro

# bytecode VM
cargo run -- bcrun examples/hello.moro

# собрать .morobc и запустить
cargo run -- bcbuild examples/hello.moro -o hello.morobc
cargo run -- bcrun hello.morobc

# нативный exe (нужен gcc в PATH)
cargo run -- build examples/hello.moro -o hello.exe
```

## Возможности языка

- **Объявления**: `fn`, `struct`, `class`, `impl`, `import ... as ...`, `pub`
- **Типы**: `i32`, `i64`, `bool`, `string`, `[T]`, `struct/class`, `Option[T]`, `Result[T,E]`
- **Поток**: `if/else`, `while`, `break/continue`, `return`, `match` (statement + expression)
- **Option/Result**: `Some/None/Ok/Err`, `is_some/is_none/is_ok/is_err`, `unwrap_or`, `unwrap`, `expect`
- **Коллекции/встроенные**: `print`, `len`, `clone`, `push`, `pop`
- **OOP-lite**: методы в `class/impl`, `self`/`mut self` (v1: метод возвращает обновлённый `Self`, вызов `c = c.inc();`)
- **Модули**: импорт файлов, квалифицированные вызовы/типы `math.add(...)`, `math.Point { ... }`

## Safety-модель (MVP)

- Нет `unsafe`, ручной памяти, `null`
- `let` immutable по умолчанию; мутации через `mut`
- Move/use-after-move для non-copy значений (`string`, `[T]`, struct, non-copy `Option/Result`)
- `Option/Result` copy, если внутренние типы copy
- Консервативный статический move-check + runtime checks (bounds и др.)
- Диагностики со span'ами где доступны

## Ограничения

- Нет borrow checker/reference lifetimes (`&`, `&mut`)
- Нет user-defined enums/generics/traits/наследования
- `push/pop` требуют первым аргументом mutable идентификатор массива
- `match` expression поддерживает expression arms (не block arms)
- `.morobc` — простой версионированный JSON-формат (MVP)
- Поведение рантаймов проверяется parity harness, но edge cases возможны

## Структура

- `SPEC.md` — черновик спецификации
- `src/` — lexer/parser/typecheck/interpreter/bytecode/codegen_c
- `examples/` — примеры `.moro`
- `tests/` — unit/integration/parity тесты
