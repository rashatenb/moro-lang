# Учебник Moro (русский)

Добро пожаловать в Moro! Этот учебник проведёт от первой программы до карт,
модулей и работы с файлами. Все примеры запускаются так:

```
moro run examples/hello.moro
moro bcrun examples/hello.moro    # через байткод (кэшируется между запусками)
moro build examples/hello.moro    # скомпилировать в exe через C
```

## 1. Первая программа

```moro
fn main() {
    print("Привет, мир!");
}
```

`print(x)` выводит значение и переводит строку. Точка входа — функция `main`.

Ещё: [examples/hello.moro](examples/hello.moro),
[examples/string_interpolation.moro](examples/string_interpolation.moro) —
строки с интерполяцией: `f"значение: {x}"`.

## 2. Переменные, типы и арифметика

```moro
fn main() {
    let x = 41;              // неизменяемая переменная, тип выводится
    let mut y: i64 = 1;      // изменяемая переменная с аннотацией
    y = y + x;
    print(y);                // 42
    print(0xFF);             // 255 — hex-литерал
    print(1_000_000);        // разделители-подчёркивания
    let pi: f64 = 3.14159;
    print(pi * 2.0);         // смешанная арифметика int/float
    print("аб" * 3);         // повтор строки: аб аб аб
}
```

Типы: `i32`, `i64`, `f64`, `bool`, `string`, массивы `[T]`, `Option[T]`,
`Result[T, E]`, `Map[K, V]`, структуры.

Unicode-идентификаторы поддерживаются: `let переменная = 5;`

## 3. Условия и циклы

```moro
fn main() {
    let mut i = 0;
    loop {                       // бесконечный цикл (while true)
        i = i + 1;
        if i >= 3 { break; }
    }
    print(i);                    // 3
    while i > 0 { i = i - 1; }
    for x in [10, 20, 30] { print(x); }
    for j in 0..3 { print(j); }  // диапазон (не включая конец)
}
```

`if` может быть выражением: `let s = if ok { "да" } else { "нет" };`

## 4. Функции

```moro
fn fib(n: i64) -> i64 {
    if n <= 1 { return n; }
    return fib(n - 1) + fib(n - 2);
}

fn main() {
    print(fib(10)); // 55
}
```

Функции можно вызывать до их объявления (forward references работают).

## 5. Структуры и методы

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
    let q = Point { x, y }; // shorthand: поля из переменных с теми же именами
    print(q.x + q.y);       // 3
}
```

Ещё: [examples/structs.moro](examples/structs.moro), [examples/class.moro](examples/class.moro).

## 6. Option и Result

`Option[T]` — значение может отсутствовать (`None` / `Some(v)`), `Result[T, E]` —
успех или ошибка (`Ok(v)` / `Err(e)`). Распаковка — встроенные `unwrap(x)` и
`expect(x, "текст ошибки")`, а также оператор `?` внутри функции, возвращающей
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

Ещё: [examples/option_result.moro](examples/option_result.moro).

## 7. Строки и массивы

Строки индексируются по символам (**`s[i]` возвращает строку из одного символа**),
поддерживаются `\n`, `\t`, `\\`, `\"`, `\0` и `\u{41}`:

```moro
fn main() {
    let s = "  Hello, Moro!  ";
    print(s.trim());
    print(len("x\0y"));                    // 3 — встроенный NUL учитывается везде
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

Массивы: `push(xs, v)`, `pop(xs)` (возвращает Option), `xs[i]`, `len(xs)`,
`for x in xs`. Сортировка: `sort(xs)` сортирует **на месте** (нужна `let mut`):

```moro
fn main() {
    let mut xs = [3, 1, 2];
    sort(xs);
    print(xs[0]);  // 1
    print(xs[2]);  // 3
}
```

Ещё: [examples/sort.moro](examples/sort.moro).

## 8. Карты (Map)

`Map[K, V]` — ассоциативный массив. Ключ: `string`, `i32` или `i64`. Пустая карта
создаётся через `map_new()` с аннотацией типа:

```moro
fn main() {
    let mut counts: Map[string, i64] = map_new();
    map_insert(counts, "apple", 3);
    map_insert(counts, "apple", 5);        // перезапись существующего ключа
    map_insert(counts, "pear", 1);
    print(len(counts));                    // 2
    print(unwrap(map_get(counts, "apple"))); // 5
    print(map_contains(counts, "pear"));   // true
    print(unwrap(map_remove(counts, "pear"))); // 1
    print(len(counts));                    // 1
    print(is_none(map_get(counts, "kiwi")));   // true
}
```

Карты разделяемые (shared): вставка через алиас видна везде. `clone(m)` делает
глубокую копию. Равенство карт — попарное по порядку вставки.

Ещё: [examples/hashmap.moro](examples/hashmap.moro).

## 9. Математика

`abs`, `min`, `max`, `clamp(x, lo, hi)`, `sign`, `pow(a, b)`, `sqrt(x)`:

```moro
fn main() {
    print(sqrt(16.0));   // 4
    print(sqrt(2));      // ~1.414 (целое приводится к f64)
    print(pow(2, 10));   // 1024
    print(clamp(15, 0, 10)); // 10
}
```

## 10. Файлы и ввод/вывод

```moro
fn main() {
    let r = read_file("data.txt");        // Result[string, string]
    if is_ok(r) {
        let text = unwrap(r);
        print(text);
    }
    let w = write_file("out.txt", "hello"); // Result[i64, string] — байты записано
    print(is_ok(w));
    print(file_exists("out.txt"));        // true
    let line = read_line();               // тоже Result — строка из stdin
    print(args());                        // аргументы командной строки после --
    print(env_get("PATH") != "");         // true, окружение
}
```

Ещё: [examples/file_io.moro](examples/file_io.moro).

## 11. Модули

Файл `lib.moro`:

```moro
pub fn double(n: i64) -> i64 { return n * 2; }
pub struct Counter { n: i64 }
impl Counter {
    pub fn get(self) -> i64 { return self.n; }
}
pub fn make_counter(start: i64) -> Counter { return Counter { n: start }; }
```

Файл `main.moro`:

```moro
import "lib.moro" as lib;

fn main() {
    print(lib.double(21));                  // 42
    let c = lib.make_counter(7);
    print(c.get());                         // 7 — метод импортированной структуры
}
```

Импорты — относительные пути файлов. Видимость: только `pub`-сущности видны снаружи.

Ещё: [examples/modules/main.moro](examples/modules/main.moro).

## 12. Enum'ы (перечисления)

Enum — тип с несколькими вариантами (сумма типов). Варианты бывают без данных
и с tuple-полями разных типов:

```
enum Color { Red, Green, Blue }

enum Shape {
    Circle(f64),
    Rect(f64, f64),
    Point,
}

let c = Color::Red;              // вариант без данных
let s = Shape::Circle(2.0);      // вариант с данными
print(c);                        // Red
print(s);                        // Circle(2)
```

Конструирование — `EnumName::Variant(args)`. Тип варианта — сам enum, поэтому enum'ы
можно хранить в массивах, возвращать из функций и делать рекурсивные типы
(`enum IntList { Nil, Cons(i64, IntList) }`).

Разбор — через `match`; поля варианта связываются как обычные переменные,
а внутри варианта можно матчить литералы:

```
match Shape::Rect(3.0, 4.0) {
    Shape::Circle(r) => { print(r); }
    Shape::Rect(w, h) => { print(w * h); }   // 12
    Shape::Point => { print(0); }
}

match cmd {
    Command::Move(0) => { print("в начале"); }  // вложенный литерал
    Command::Move(n) => { print(n); }
    Command::Quit => { print("выход"); }
}
```

Match по enum обязан покрывать все варианты (или иметь `_`-арм либо связывающий
паттерн `x => ...` — такие паттерны теперь работают везде). Enum-значения не-copy,
как структуры: после использования переменная считается перемещённой. В версии 1.3
enum'ы по-прежнему только в том же файле, но `x.clone()` теперь работает для enum'ов
и структур (свой метод `clone` из `impl`, если он есть, выигрывает), `impl`-блоки для
enum'ов доступны (методы, `match` по `self`, статические вызовы вида `Color.red()`),
а в `match` появились struct-паттерны: `Point { x, y }`, `Point { x: px, .. }`.

## 13. Замыкания

Функции можно создавать прямо в выражении — лямбды (анонимные функции):

```moro
fn main() {
    let add = fn(x: i64, y: i64) -> i64 { return x + y; };
    print(add(2, 3)); // 5
}
```

Тело лямбды — блок `{ ... }`, как у обычной функции: результат возвращается только явным `return` (хвостовое выражение — это просто оператор, а не return). Если лямбда возвращает значение, аннотация `-> Тип` обязательна; без неё лямбда возвращает `()`, и `return x;` внутри неё — ошибка типа.

Лямбда захватывает переменные по значению в момент создания (snapshot): позднейшие изменения захваченных переменных не видны внутри:

```moro
fn main() {
    let mut n: i64 = 10;
    let f = fn(x: i64) -> i64 { return x + n; };
    n = 99;
    print(f(1)); // 11, а не 100
}
```

Параметры лямбды перекрывают захваченные имена. Лямбда не рекурсивна: её собственное имя из `let f = fn...` внутри тела не определено (`unknown function 'f'`). Если переменная уже перемещена (moved) до создания лямбды, её использование внутри — ошибка `use of moved value`.

Именованные функции тоже можно использовать как значения:

```moro
fn inc(x: i64) -> i64 { return x + 1; }
fn main() {
    let g = inc;
    print(g(41)); // 42
}
```

Вызов через переменную, поле, индекс или сразу по выражению работает одинаково: `(fn(x: i64) -> i64 { return x * 2; })(21)` — `42`. Встроенные функции (`len`, `print` и т.д.) значениями быть не могут: `let f = len;` — ошибка `undefined variable`.

Функции печатаются как `<fn>` и сравниваются по личности: одна и та же функция с равными захватами равна сама себе (`f == f`).

## 14. Дженерики

Параметры типов объявляются в угловых скобках на структурах, функциях, enum'ах и `impl`-блоках, а конкретные типы указываются в квадратных скобках в месте использования:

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

Аргументы типов обычно выводятся из аргументов вызова, полей структуры и ожидаемого типа (например, из аннотации переменной), поэтому указывать их явно необязательно. Явные аргументы проверяются по арности и типам полей: `Pair[i32]` для структуры с двумя параметрами — ошибка `struct 'Pair' expects 2 type argument(s), got 1`, а параметр, который нельзя вывести, даёт ошибку `cannot infer`.

Дженерики проверяются на этапе проверки типов и стираются в рантайме: интерпретатор, байткод и C-бэкенд выполняют одну и ту же программу одинаково. Generic-функцию можно присвоить в переменную — параметры выведутся на каждом вызове: `let f = id; print(f(3)); print(f("x"));`.

Импортированные enum'ы можно конструировать напрямую по квалифицированному имени — `lib.Choice[i32]::Wrap(7)`. Паттерн при этом можно писать как квалифицированно (`lib.Choice::Wrap(v)`), так и plain-именем (`Choice::Wrap(v)`) — матчинг суффиксный в обоих направлениях:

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

Между модулями plain- и квалифицированные имена одного и того же enum'а совместимы: значение `Choice[string]`, сконструированное в main, можно передать в функцию из lib, ожидающую `lib::Choice[string]`, и наоборот; `==` и `!=` для таких значений сравнивают вариант и payload. Несвязанные enum'ы (`a::E` и `b::E`) при этом по-прежнему несовместимы — typecheck не даст их сравнивать.

## 15. REPL

Интерактивная сессия: `moro repl`. Выражения печатают результат, переменные и
функции сохраняются между строками, выход — `exit`/`quit`:

```
» let x = 41;
» x + 1
42
» fn double(n: i32) -> i32 { return n * 2; }
» double(x)
82
```

## 16. Traits

Трейт — это контракт: перечислены сигнатуры методов без тел. Реализация `impl Trait for Type` должна быть полной и сигнатур-эквивалентной.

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

Вывод:

```
25
```

## 17. Ошибки

Ошибки времени выполнения едины во всех бэкендах (интерпретатор, байткод, C):

```
main.moro:3:20: RuntimeError: division by zero
```

Формат: `путь:строка:колонка: RuntimeError: сообщение`. В байткоде позиции хранятся
в формате BC v6 — старые `.morobc` (v5 и раньше) отклоняются с сообщением
`unsupported bytecode version {v} (expected 6)`; перегенерируйте через `moro bcbuild`.

## 18. Новое во 2.0

- **Защитные ветки `match`**: в матче можно писать `pattern if cond => body` —
  защита срабатывает только когда условие истинно.
- **Литералы вида `.5`**: `.5` и `.25` теперь считаются числами с плавающей точкой.
- **Вложенные блоковые комментарии**: `/* ... /* ... */ ... */` — блоковый
  комментарий заканчивается только после закрывающего `*/`.
- **Составные типовые аргументы трейтов**: `impl Box<Option[i64]> for Sq` —
  типовые аргументы трейта могут быть составными (`Option[...]`/`[...]`).
- **Строки**: `s[i]` и `substring(s, start, len)` индексируют/вырезают строки
  по символам.

```moro
fn main() {
    print(.5);                 // литерал 0.5 без цифры перед точкой
    /* внешний /* вложенный */ всё ещё внешний */
    let s = "hello";
    print(s[1]);              // e
    print(substring(s, 1, 2)); // el
}
```

## Стандартная библиотека (кратко)

- Строки: `len`, `trim`, `to_upper`, `to_lower`, `repeat`, `contains`, `starts_with`, `ends_with`, `replace`,
  `split`, `join`, `char_at` (Option), `substring`, `index_of`, `to_string`,
  `parse_int` (Result), `parse_float` (Result), `is_empty`, методы через точку тоже работают (`s.trim()`, `xs.len()`).
- Массивы: `push`, `pop`, `len`, `sort`, `reverse`, `clone`.
- Карты: `map_new`, `map_insert`, `map_get`, `map_contains`, `map_remove`, `map_keys`, `map_values`, `len`, `clone`.
- Option/Result: `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap`, `expect`,
  `unwrap_or`, `ok_or`, оператор `?`.
- Файлы/процесс: `read_file`, `write_file`, `file_exists`, `read_line`, `args`, `env_get`, `exit`.
- Математика: `abs`, `min`, `max`, `clamp`, `sign`, `pow`, `sqrt`.
- Прочее: `print`, `assert(cond, "msg")`, `panic("msg")`.

Полная спецификация — [SPEC.md](SPEC.md), история изменений — [CHANGELOG.md](CHANGELOG.md).
