# oxidized

A small toy language that transpiles a custom `.ox` syntax into Rust source,
which is then compiled with `rustc`. Written as a hand-rolled lexer →
recursive-descent parser → AST → transpiler pipeline, with an optional
static-checking pass in between.

Values are dynamically typed by default (backed by a `DynamicValue` runtime
enum in the generated Rust), but a variable, parameter, or return type can be
pinned to a concrete Rust primitive with an annotation — mixing static and
dynamic code is meant to just work, converting between the two at whichever
boundary needs it.

## Building

```sh
cargo build --release
```

The binary is `target/release/oxidized`. Everything below assumes it's on
your `PATH` or you're invoking it as `./target/release/oxidized`.

## CLI

```sh
oxidized <file.ox> [-o <output.rs>]        # implicit `build`
oxidized build <file.ox> [-o <output.rs>]  # transpile to Rust, write a .rs file
oxidized run <file.ox> [args...]           # compile and execute, streaming output (args reach `args()`)
oxidized check <file.ox>                   # typecheck only — no .rs file, no rustc
oxidized test <file.ox|dir>... [--filter s] [--nocapture]  # run every `fn test_*()`
```

`run` and `check` resolve `import` statements relative to the given file.
`build`'s default output path is `<file>.rs` next to the input; pass `-` as
the input to read from stdin (writes transpiled Rust to stdout, and does not
support `import` since there's no file to resolve relative paths against).

A located error is printed with the offending source line and a caret under
it, so you can see where it is without opening the file:

```
 oxidized: type error: type mismatch: `x` expected `Int` but found `String` at line 2, col 5
   --> 2:5
    |
  2 |     let x: Int = "hello"
    |     ^^^
```

The generated Rust compiles warning-free for every program in `examples/`
(a test enforces it), so any `rustc` output you do see points at a real problem.

Everything after the file on `oxidized run` is passed to the program: inside
it, `args()` is a `List` whose first element is the `.ox` file as you named it
(`args()[1]` is the first argument you gave). A program built with
`oxidized build` and run directly gets its own executable path there instead.
Under `--wasm` the same arguments reach the module through WASI.

### Testing

`oxidized test <file.ox|dir>...` runs every top-level `fn test_*()` that takes no
parameters. A directory is searched recursively for `test_*.ox` and `*_test.ox`.

```
fn add(a, b) { return a + b }
fn test_add() { assert_eq(add(2, 3), 5) }
fn test_add_negative() { assert_eq(add(-1, 1), 0) }
fn test_add_wrong() { assert_eq(add(1, 1), 3) }
```

```
  PASS test_add
  PASS test_add_negative
  FAIL test_add_wrong
       assert_eq failed: left=2, right=3

2 passed, 1 failed
```

- The file is compiled once. Its own `fn main` is **not** run (`oxidized run` is
  unaffected: test functions are ordinary functions there). `import` works as usual,
  so a test file can `import "../src/app.ox"` and test the real code.
  A file that declares host-provided `fn native` functions (an embedded game's rules, say) can be
  imported and tested too. Under `oxidized test`, each native gets a stub:
  - If a test provides a `mock fn native_name(...)` implementation, that mock is used instead
  - Otherwise, calling the native panics with a clear error message
  This allows testing pure functions fully, and functions that call natives when you provide mocks.

#### Mocking Natives

When testing code that calls `fn native` functions, you can provide mocks:

```
fn native host_rng() -> Int;

fn roll_damage(base: Int) -> Int {
    return base + host_rng() % 10
}

# Declare a mock for testing
mock fn host_rng() -> Int {
    return 5
}

fn test_roll_damage() {
    assert(roll_damage(10) == 15)  # 10 + 5
}
```

- A `mock fn name(...)` declares a test-only implementation of a native
- Mocks are only active under `oxidized test` (not in `run` or `build`)
- Each test file can declare its own set of mocks (they don't leak between files)
- A mock must match the native's signature (parameters, return type)
- If no mock is provided, calling the native panics with a clear error message

This enables testing code that depends on host functions (game logic, physics,
random numbers, etc.) with deterministic, isolated mocks.

- Each test runs in isolation under a panic guard on a big stack: a failing,
  panicking or `Err`-returning test is reported and the rest still run. A test
  that returns `Err(e)` fails with `e`; returning `Ok(..)` or nothing passes.
- What a test prints is captured and shown (indented, after `|`) only for failing
  tests, or for all tests with `--nocapture`. `--filter s` runs tests whose name
  contains `s`.
- A test that calls `exit()` fails, and the tests after it are reported as not run
  (the process is gone). The command exits `1` if any test failed or any file
  failed to compile, `0` otherwise.
- `assert(cond[, msg])` as usual; `assert_eq(a, b)` and `assert_ne(a, b)` panic with
  both values (and their types when the printed forms match, e.g. `1` vs `"1"`).
- `{` in a string literal starts interpolation: write `{{` and `}}` for literal braces.

### WebAssembly

Pass `--wasm` to `build` or `run` to target WebAssembly instead of a native
binary:

```sh
oxidized build <file.ox> --wasm [-o <output.wasm>]  # compile to a .wasm module
oxidized run <file.ox> --wasm                       # compile and execute under Node's WASI
```

The generated Rust doesn't change — the same `rustc` invocation just gets a
different `--target`. Concretely:

- `build --wasm` compiles with `rustc --target wasm32-wasip1`, so it needs
  that target installed: `rustup target add wasm32-wasip1`. The default
  output path is `<file>.wasm`.
- `run --wasm` does the same, then executes the module with `node`, using
  `node:wasi` to supply WASI preview1 (stdio, args, env) — output streams
  live and the process's exit code is forwarded, just like a native `run`.
  Needs a `node` on `PATH` with `node:wasi` support.

wasm32-wasip1 (not wasm32-unknown-unknown) is the target because the
generated Rust uses `println!`/`std::process::exit` like any other oxidized
program, and WASI is what gives those a host to call into without a custom
JS shim reimplementing libc.

## Language tour

### Variables

```
let x = 5                  # dynamically typed
let y: i32 = 5             # pinned to a concrete Rust type
x = 10                     # plain assignment (x must already be declared)
```

Re-`let`-ing an existing name reassigns it rather than shadowing — a repeated
`let x = ...` in the same function is how loops mutate their counters (see
`while` below), since there's no separate mutable-binding syntax.

An unannotated variable still gets checked when its type is evident: after
`let x = -2.5`, `x % 2` is a compile error (Float vs Int). The checker tracks
a variable's type only while every value assigned to it has the same known
type — reassigning it from a call, a different type, or a loop variable turns
the checking off for that name, so dynamic code is never rejected for it.

Recognized type names: `i32`, `i64`, `f32`, `f64`, `bool`, `String`/`string`,
`Int` (alias for `i64`), `Float` (alias for `f64`), `List`. Any other name
(e.g. a struct type) is treated as dynamic.

### Functions

```
fn add(a: i32, b: i32) -> i32 {
    return a + b
}

fn greet(name) {              # untyped params/return default to dynamic
    print("hello,", name)
}
```

Functions can be nested inside other functions. `main` is the entry point
and its return type is always treated as `()`. Only declarations
(`fn`/`struct`/`enum`/`impl`/`import`) can appear at the top level of a
file — everything else goes inside a function.

A function with a declared return type must `return` a value on every
path (an `if` only counts when it has an `else` and both branches return);
the checker rejects one that can fall off its end. An untyped function that
falls off its end returns `None`, the same as a lambda. Parameters can be
reassigned like any other variable.

`i32`/`i64` (and `f32`/`f64`) are interchangeable — a value of one is
converted when passed where the other is expected, and an integer is
widened when passed to a `Float` parameter. Going the other way (float to
integer) loses the fraction, so it needs an explicit cast.

#### Casts

```
let n: Int = 3.7 as Int       # 3 — truncates toward zero
let f = 5 as Float            # 5.0
let parsed = "42" as Int      # 42 — panics if the string isn't a number
let s = 7 as String           # "7"
let b = 0 as bool             # false — nonzero numbers and "true" are true
```

`expr as Type` converts between `Int`/`i32`/`i64`, `Float`/`f32`/`f64`,
`String`, and `bool`, and binds tighter than any operator (`x as Float + y`
casts only `x`). A cast that can't succeed (a non-numeric string to `Int`,
a list to `Float`) panics at runtime. Casting to a struct type is accepted
and leaves the value unchanged; casting to a name that isn't a type is a
checker error.

### Control flow

```
if x > 0 {
    print("positive")
} else {
    print("non-positive")
}

while x > 0 {
    x = x - 1
}

for item in xs {              # xs must be a List
    print(item)
}
```

`if` is also an **expression**: `let label = if n % 2 == 0 { "even" } else { "odd" }`,
`return if a > b { a - b } else { b - a }`, `print(if ok { 1 } else { 0 })`. The
`else` is required, `else if` chains work, and each branch is one expression or
a block whose last line is the value (`if c { let t = f(x)\n t * 2 } else { 0 }`).
It is sugar for a two-armed `match` on the condition, so it follows the same
rules as one: all branches produce a value, or none do. The same holds for an
`if ... else ...` that ends a `match` arm block — it gives the block its value.
(`return` followed by `if` on the *next* line is still a bare `return`.)

`break` and `continue` work inside `while`/`for`; using either outside a loop
is a typecheck error. There's no C-style numeric `for` — use `range(a, b)`
(see Builtins) with a `for` loop instead.

### Operators

Arithmetic: `+ - * / %`. Comparison: `== != < > <= >=`. Logical: `&& || !`,
with real short-circuit evaluation. Unary: `-x`, `!x`.

Compound assignment: `x += 1`, `-=`, `*=`, `/=`, `%=`. It is sugar for
`x = x + (1)` — the right side is evaluated first as a whole, so
`x *= 3 + 4` is `x = x * (3 + 4)` — and works on a variable, a struct field
(`self.balance -= fee`) or a list element (`xs[i] += 1`), including
operator-overloaded structs and strings (`s += "!"`). The target is read and
written, so for fields and elements its path may not contain a call
(`xs[f()] += 1` is rejected; `xs[i + 1] += 1` is fine).

Assignment reaches into lists and structs through any path rooted at a
variable: `xs[i] = v`, `grid[r][c] = v`, `o.p.x = v`, `cells[i].marked = true`,
`self.items[i] = v` (which makes the method mutate its receiver). The value
and each index are evaluated first, so `xs[0] = xs[1]` and
`xs[xs[0]] = 1` behave as written. Values are copied on assignment, so
`let b = a` then `b[0] = 1` leaves `a` alone. Out-of-range indexes (including
negative ones) panic, and strings and tuples can't be assigned into. A
variable annotated `List` works too (`let xs: List = ...; xs[0] = 1`); one
annotated with a scalar type (`Int`, `String`, ...) has nothing to assign into.

Trailing commas are allowed in every comma-separated list: call arguments,
parameters, list and tuple literals, struct fields and constructions, enum
variants and payloads, patterns, and `match` arms.

### Lists and strings

```
let xs = [1, 2, 3]
print(xs[0])                  # indexing
print(len(xs))                # 3
let ys = push(xs, 4)          # push returns a NEW list — xs is unchanged
let zs = slice(xs, 0, 2)      # [1, 2]

let s = "hello"
print(s[0])                   # "h" — string indexing returns a 1-char string
print(len(s))                 # 5
print(slice(s, 0, 3))         # "hel"
```

`push` is functional rather than mutating, matching the reassign-via-`let`
idiom used everywhere else in the language: `xs = push(xs, 4)` to grow a list
in place.

### Structs

```
struct Point {
    x: Int,
    y: Int
}

fn main() {
    let p = Point(x: 3, y: 4)   # construction uses (), not {} — see note below
    print(p.x)
}
```

Construction uses parentheses with named fields (`Name(field: value, ...)`)
rather than brace syntax, specifically to avoid the classic ambiguity (also
present in Rust) between a struct literal and a block starting an `if`/`while`
condition. The checker validates a construction's fields against the
declaration (missing or unrecognized fields are caught before `rustc` runs),
but there's no per-file namespacing — struct (and function) names share one
flat global scope.

A variable's fields can be reassigned in place:

```
let p = Point(x: 3, y: 4)
p.x = p.x + 1
print(p)          # Point { x: 4, y: 4 }
```

Only a variable's own field can be assigned (`p.x = ...`, not
`p.inner.x = ...` or `list[0].x = ...`), and the checker rejects a field the
struct doesn't declare. Struct values are still copied when passed to a
function or stored elsewhere, so assigning to a field only changes that one
variable.

#### Methods

```
impl Point {
    fn dist(self) -> Int {
        return self.x * self.x + self.y * self.y
    }

    fn add(self, other: Point) -> Point {
        return Point(x: self.x + other.x, y: self.y + other.y)
    }
}

fn main() {
    let p = Point(x: 3, y: 4)
    print(p.dist())          # 25
}
```

A method's first parameter is conventionally named `self` (not a keyword —
just a naming convention the checker and transpiler both recognize) and
takes no type annotation. `receiver.method(args)` is resolved by static
dispatch at compile time: the checker has to know the receiver's struct
type statically (from a `let`/param binding or a direct construction
expression) to find its `impl` block, and hard-errors otherwise — calling a
method on, say, a struct returned from a function with no declared return
type is a checker error today, not a runtime dispatch. There's no dynamic
dispatch, no trait-like interface, and no method that isn't declared inside
some `impl StructName { ... }` block.

A method can update its receiver by assigning to `self`'s fields — the
caller's variable sees the change:

```
impl Counter {
    fn inc(self) {
        self.n = self.n + 1
    }
}

fn main() {
    let c = Counter(n: 0)
    c.inc()
    c.inc()
    print(c.n)    # 2
}
```

That includes a method that only calls another such method on `self`.
Called on something that isn't a variable (`make_counter().inc()`), the
update has nowhere to go and is discarded.

#### Generics

```
fn identity<T>(x: T) -> T {
    return x
}

struct Pair<A, B> {
    first: A,
    second: B,
}

enum Tree<T> {
    Leaf,
    Node(T, Box<Tree<T>>),
}

fn main() {
    print(identity(5))       # 5
    print(identity("hi"))    # hi
    let p: Pair<Int, String> = Pair(first: 1, second: "hello")
    print(p.first)           # 1
    let t = Tree::Node(42, Tree::Leaf())
}
```

A type parameter (`<T, ...>` after a `fn`/`struct`/`enum` name) is leniency purely
at the checker level, not a real static Rust generic: `T` is just an
ordinary type annotation that happens to name a type parameter instead of a
primitive or a struct, and the transpiler already treats any such
unrecognized name as fully dynamic — same as a struct type — so a generic
function, struct, or enum compiles to exactly the same `DynamicValue`-based code
it would without the `<T>`. What the checker *does* enforce is
consistency: within one call or one struct/enum construction, every field or argument
position sharing the same type parameter must resolve to the same type
(`pair<A>(a: A, b: A)` called as `pair(1, "two")` is a
checker error), but there's no unification across separate calls — this
is deliberately lightweight, not a full generics/inference system.

`Box<T>` is a type annotation only (it marks a self-referential field, see
above); there is no `Box(...)` expression, and values are never wrapped: write
`Tree::Node(42, Tree::Leaf())`.

Generic type instantiation is specified with `Type<Arg1, Arg2, ...>` syntax
in type annotations. For example, `Pair<Int, String>` is a pair of an
integer and a string.

### Functions as values

A function with **no type annotations** on any parameter or its return type
can be stored in a variable, passed as an argument, and called through that
value:

```
fn inc(x) {
    return x + 1
}

fn apply(f, x) {
    return f(x)
}

fn main() {
    let g = inc
    print(g(5))          # 6
    print(apply(inc, 10)) # 11
}
```

This is higher-order functions (passing already-declared functions around).
Trying to use a *statically typed* function this way (e.g. one with
`-> i32`) is a typecheck error, since a runtime function value needs a
uniform calling convention that a concretely-typed Rust function doesn't
have.

Any expression that yields a function value can be called directly:
`ops[i](x)`, `make(10)(1)`, `s.adder()(2)`, `(f)(3)`, `t.0(4)`. Calling
something the checker knows is not a function (an `Int` result, `print(..)`)
is a compile error. Because statements need no separator, the `(` of such a
call must be on the same line as what it calls: a line that starts with `(`
starts a new statement.

### Closures

```
fn main() {
    let y = 10
    let addY = fn(x) {
        return x + y
    }
    print(addY(5))    # 15
    y = 999
    print(addY(5))    # 15 — addY already captured y's value, unaffected by the mutation above

    let make_adder = fn(a) {
        return fn(b) {
            return a + b
        }
    }
    let add5 = make_adder(5)
    print(add5(2))    # 7
}
```

`fn(params) { body }` is a lambda literal — an anonymous, unnamed function
value, valid only in expression position (a statement starting with `fn` is
always a named function declaration). Unlike a named function's parameters,
a lambda's parameters (and its return) can never carry a type annotation —
a lambda is always fully dynamic. A lambda captures every enclosing-scope
variable it references **by value**, at the point the lambda literal is
evaluated: the capture is an independent clone from that moment on, so a
later mutation of the original variable (as with `y` above) never affects
an already-created closure, and closures can nest, with an inner lambda
transitively capturing whatever it needs from an outer one (`make_adder`
above). A lambda parameter shadows an outer variable of the same name
rather than capturing it.

A lambda can also **assign** to a captured variable, giving it persistent
state across calls to that same closure instance:

```
fn make_counter() {
    let n = 0
    let inc = fn() {
        n = n + 1
        return n
    }
    return inc
}

fn main() {
    let c1 = make_counter()
    print(c1())    # 1
    print(c1())    # 2

    let c2 = make_counter()
    print(c2())    # 1 — a separate call to make_counter captured a separate n
    print(c1())    # 3 — c1's own state is untouched by c2
}
```

This still fits "capture by value": each *call* to `make_counter` clones
`n`'s value at that moment into a fresh, independent cell that only `inc`
(and anything `inc` itself creates) can see or mutate — there's no shared
mutable reference back to the `n` in `make_counter`'s own scope, so mutating
inside the closure never affects the original, and two closures created
from separate calls never share state. Within *one* closure's own lifetime,
though, its mutations persist and accumulate across every call to it, and a
nested lambda that also touches the same captured variable shares that same
persistent cell with the lambda it's nested in, rather than getting its own
independent copy:

```
fn main() {
    let n = 0
    let outer = fn() {
        n = n + 1               # outer's own mutation persists across calls to outer
        let inner = fn() {
            n = n + 10           # inner shares outer's n, not an independent copy
            return n
        }
        return inner()
    }
    print(outer())    # 11
    print(outer())    # 22
}
```

### Enums and pattern matching

```
enum Shape {
    Circle(Int),
    Rect(Int, Int),
    Point
}

fn area(s) {
    return match s {
        Circle(r) => r * r * 3,     # 3 as a stand-in for pi
        Rect(w, h) => w * h,
        Point() => 0
    }
}

fn main() {
    let c = Shape::Circle(5)
    print(area(c))    # 75
    print(c)           # Circle(5)
}
```

An `enum` declares a fixed set of variants, each with an optional
tuple-style payload (`Circle(Int)`) or none (`Point`) — or a struct-style
payload (`Click { x: Int, y: Int }`, see "Nested patterns, struct-style
variants and guards" below). A variant is constructed as
`EnumName::Variant(args)`, always with parentheses even for a
no-payload variant (`Shape::Point()`), for the same reason struct
construction always uses `()`: keeping construction syntax uniform and
unambiguous.

`match` is an **expression** (each arm is one expression or a `{ ... }`
block — see "Match arms with blocks" below), evaluated against a scrutinee
expression. A pattern is one of:

- `EnumName::Variant(a, b)` or the unqualified `Variant(a, b)` — matches
  that variant and binds its payload positionally; a no-payload variant's
  pattern still needs explicit empty parens (`Point()`), which is what
  disambiguates it from...
- a bare name with no parens (`x`), which always matches and binds the
  *whole* scrutinee value under that name — a catch-all, not a
  zero-payload variant pattern;
- `_`, which always matches and binds nothing;
- a literal (`0`, `"str"`, `true`), which matches on equality — useful for
  matching a plain `Int`/`String`/`Bool` scrutinee rather than an enum one.

When the scrutinee's enum type is statically known (from a `let`/param
binding or a direct `EnumName::Variant(...)` construction), the checker
requires the arms to be **exhaustive**: every declared variant must be
covered, unless some arm uses `_` or a bare-name catch-all. A match on a
scrutinee whose type isn't statically known skips this check entirely,
consistent with every other check in this language never flagging a value
of unknown type.

#### Nested patterns, struct-style variants and guards

Patterns nest to any depth. Inside a variant's payload (or a tuple pattern)
you may use another variant pattern, a struct pattern, a tuple pattern, a
literal (including negative numbers), `_`, or a name:

```
struct Point { x: Int, y: Int }
enum Shape { Circle(Int), Rect(Point, Int), Empty }
enum Pair { One(Int), Two(Int, Int) }
enum Opt { Some(Pair), Nothing }

fn area(s: Shape) {
    return match s {
        Shape::Rect(Point(x, y), 0) => x + y,        # struct pattern, literal
        Shape::Rect(Point { x, .. }, w) => x * w,     # by field name; `..` skips the rest
        Shape::Circle(r) => 3 * r * r,
        Shape::Empty() => 0
    }
}

fn total(o: Opt) {
    return match o {
        Opt::Some(Pair::Two(a, b)) => a + b,          # variant inside a variant
        Opt::Some(Pair::One(a)) => a,
        Opt::Nothing() => 0
    }
}

fn main() {
    print(area(Shape::Rect(Point(x: 2, y: 3), 0)))   # 5
    print(area(Shape::Rect(Point(x: 2, y: 3), 4)))   # 8
    print(total(Opt::Some(Pair::Two(4, 2))))          # 6
}
```

`Name(p, q)` is a struct pattern when `Name` is a struct and no enum declares
a variant called `Name` (qualify as `Enum::Variant(...)` to force the variant
reading); the sub-patterns follow the struct's field declaration order.
`Name { field, other: pattern, .. }` names fields instead: a bare `field` is
shorthand for `field: field`, and every field must be listed unless the
pattern ends in `..`. The same name may not be bound twice in one pattern
(`Pair::Two(a, a)` is an error); `_` may repeat freely.

**Struct-style variants.** A variant may declare named fields. It is
*constructed* with named arguments in parentheses — the same
`name: value` form struct construction uses, written `Enum::Variant(...)` —
and *matched* with braces:

```
enum Ev {
    Click { x: Int, y: Int },
    Key { code: Int, shift: Bool },
    Quit
}

fn describe(e: Ev) {
    return match e {
        Ev::Click { x, y: 0 } => "click on the axis at {x}",
        Ev::Click { x, y } => "click {x},{y}",
        Ev::Key { code, shift: true } => "SHIFT {code}",
        Ev::Key { code, .. } => "key {code}",
        Ev::Quit() => "quit"
    }
}

fn main() {
    print(describe(Ev::Click(y: 0, x: 5)))      # fields in any order
    print(describe(Ev::Key(code: 66, shift: false)))
    print(Ev::Click(x: 1, y: 2))                 # Click(1, 2)
}
```

Named construction must give every field exactly once; positional
`Ev::Click(1, 2)` is an error for a struct-style variant, and
`Ev::Quit(v: 1)` is an error for a tuple-style one. At runtime a struct-style
variant is stored positionally (declaration order), so it prints like a
tuple-style one (`Click(1, 2)`), and `Ev::Click { x, y }` and
`Ev::Click(x, y)` are equivalent patterns.

**Guards.** An arm may carry `if condition` after its pattern; it only
matches when the condition is true (bindings from the pattern are in scope in
the guard), otherwise matching continues with the next arm:

```
fn classify(n: Int) {
    return match n {
        0 => "zero",
        x if x < 0 => "negative",
        x if x % 2 == 0 => "even",
        _ => "odd"
    }
}
fn main() {
    print(classify(-3))   # negative
    print(classify(8))    # even
    print(classify(7))    # odd
}
```

**Exhaustiveness.** For a scrutinee whose enum type is statically known, a
match must provably cover every case, looking through nested patterns:
`Opt::Some(Pair::One(a))` and `Opt::Nothing()` alone are rejected with
`not covered: Opt::Some(Pair::Two(_, _))`. A literal sub-pattern covers only
itself (except `true`/`false`, which together cover a `Bool`), so literals
need a catch-all or a name arm; a *guarded* arm covers nothing, since its
guard can fail. An arm that repeats an earlier unguarded arm's shape, or that
follows an unguarded catch-all, is reported as unreachable (a compile error).
This is a conservative syntactic check: it does not reason about, say, two
guards that together happen to cover every integer, and it never flags a
match whose scrutinee type is unknown.

### String interpolation

`{expr}` inside a string literal is replaced by the expression's value,
converted to a `String` the way `as String` would convert it:

```
let name = "world"
let n = 3
print("hello {name}!")           # hello world!
print("{n} + 1 = {n + 1}")       # 3 + 1 = 4
print("first={xs[0]} p.x={p.x}") # any expression: indexing, fields, calls
print("{{literal}} braces")      # {{ and }} are literal braces
```

An empty `{}` is left exactly as written, so placeholder-style text keeps
working. A `{` meant literally must be doubled — JSON text is written
`"{{\"a\": 1}}"` — and a `\` inside `{...}` is reported as such. The expression may contain string literals of its own
(`"{map_get(m, "k")}"`). An unclosed `{` or an expression that doesn't parse is a compile
error. Interpolation is pure sugar — `"a{x}b"` is `"a" + (x as String) + "b"`.

### Tuples

A tuple is a fixed-size group of values of any types:

```
fn divmod(a: Int, b: Int) -> (Int, Int) {
    return (a / b, a % b)
}

let t = ("bob", 41, true)       # (7,) is a one-element tuple
print(t.0)                      # positional access, same as t[0]
let (q, r) = divmod(17, 5)      # destructuring; nests, and `_` skips one
let ((a, b), c) = ((1, 2), 3)

let place = match (x, y) {      # tuple patterns: literals, names, _, nested
    (0, 0) => "origin",
    (0, y) => "on the y axis at {y}",
    (x, y) => "at {x},{y}"
}
```

`(Int, String)` is a tuple type, usable in parameters, returns and `let`
annotations. The checker rejects a pattern or annotation whose size disagrees
with a tuple literal; destructuring a tuple that comes out of a function call
checks its size when it runs. A tuple prints as `(1, a)`.

### Traits

A `trait` declares method signatures; each `impl Trait for Struct` block must
define every bodyless one with a matching signature:

```
trait Shape {
    fn area(self) -> Float
    fn name(self) -> String
}

impl Shape for Rect {
    fn area(self) -> Float { return self.w * self.h }
    fn name(self) -> String { return "rect" }
}
```

A trait method written **with a body** is a *default*: an impl inherits it unless
it defines the method itself (with the same signature). A default may call the
trait's other methods through `self`:

```
trait Shape {
    fn area(self) -> Float
    fn name(self) -> String { return "shape" }
    fn describe(self) -> String { return self.name() + ": " + str(self.area()) }
}
```

Each inheriting impl gets its own copy of the default, checked against that
struct (so a default is only checked once some impl inherits it, and an error in
it is reported there). A struct that also has a plain method of a default's name
is rejected as a duplicate definition.

A struct can implement several traits and also have a plain `impl` block.
Where the receiver's struct is known (a `let` of a construction, an annotated
parameter) the call is resolved at compile time. Where it isn't — an element of
a list, or an unannotated parameter like `fn describe(s) { s.area() }` — the call
is dispatched at runtime on the value's struct name, so a trait works as an
"any Shape" without a trait object type. The checker requires some struct to
define the method with a matching argument count; a struct that doesn't have it
panics clearly when the call runs. A method that *changes* its receiver can only
be called through a variable in that case (so there is somewhere to write the
change back), and values are passed by value, so `fn bump(c) { c.tick() }`
changes only its own copy. See [`examples/traits.ox`](examples/traits.ox).

#### Trait bounds

A generic function can require its type parameter to implement traits:

```
fn describe<T: Shape>(s: T) -> String { return s.name() + ": " + str(s.area()) }
fn report<T: Shape + Scalable>(s: T) -> Float { return s.scale(2.0) }
```

A call must pass, in a `T` position, a struct that implements every bound trait
— a struct that doesn't, or an `Int`/`String`/`List`, is a compile error (a value
of unknown type isn't checked, as elsewhere). Inside the body, a method called
on a `T`-typed parameter must be declared by one of its bound traits, with that
many arguments, and passing it to another bounded function requires that
function's bounds to be among its own. Dispatch is unchanged: still resolved at
runtime on the value's struct. Bounds also go on struct type parameters and methods' own type
parameters (see "Generic impls, bounds on structs and methods" below).

### Recursive structs

A struct may refer to its own type through `Box<T>`, which marks the field as
an indirection and is what lets the declaration be checked as finite:

```
struct Node { val: Int, next: Box<Node> }

let list = Node(val: 1, next: Node(val: 2, next: None))
```

`None` ends a chain (`while cur != None { ... }`). A struct that contains
itself *by value* (`next: Node`, or the mutual `A { b: B }` / `B { a: A }`)
is rejected, naming the cycle. Fields may name structs declared later in the
file. See [`examples/recursive.ox`](examples/recursive.ox).

### Operator overloading

A struct can define `__add__`, `__sub__`, `__mul__`, `__div__` (each takes
`self` and one operand) and `__neg__` (just `self`) to use `+ - * /` and unary
`-` on its values:

```
impl Vec2 {
    fn __add__(self, other: Vec2) -> Vec2 {
        return Vec2(x: self.x + other.x, y: self.y + other.y)
    }
}
let c = a + b          # the same call as a.__add__(b)
```

Dispatch is on the **left** operand (`2 * v` is rejected; `v * 2` can be a
scalar overload). `&&`, `||` and `%` keep their built-in meaning. The right operand is checked against the declared
parameter type, and chains like `a + b + c` resolve through the declared
return type. See [`examples/operators.ox`](examples/operators.ox).

**Comparisons** are overloaded by two methods, so the family can't contradict
itself: `__eq__` decides `==` and `!=`, and `__lt__` decides `<`, `>`, `<=` and
`>=` (`a > b` is `b < a`; `a <= b` is `not (b < a)`). Both take `self` and another
value of the same struct (`other: V` or unannotated), must be declared `-> Bool`,
and can't change `self`. A struct that defines neither compares field by field,
as before.

```
impl Version {
    fn __eq__(self, other: Version) -> Bool { return self.major == other.major }
    fn __lt__(self, other: Version) -> Bool { return self.major < other.major }
}
```

They apply wherever values are compared, including `sort(xs)`, `contains` and
`==` on lists of structs. Unlike arithmetic they dispatch at runtime on the value,
so they work whether or not the struct type is known statically. `Int` and `Float`
operands order by value (`1 < 0.5` is `false`; it was `true`).

Only values of the same kind have an order (`Int` and `Float` count as one):
`1 < "x"`, `None < 1`, or two different structs or enums can't be compared with
`< > <= >=`. That is a compile error where the checker can see both kinds and a
runtime type error otherwise; lists and tuples compare element by element under
the same rule, and one enum's values order by declaration (`Red < Green < Blue`;
`Ok(..) < Err(..)`), then by payload. `==` and `!=` work across kinds (`1 == "1"` is `false`).

### Const functions

`const fn` marks a function the compiler may evaluate at compile time:

```
const fn factorial(n: Int) -> Int {
    let acc = 1
    let i = 1
    while i <= n { acc = acc * i; i = i + 1 }
    return acc
}

print(factorial(10))   # the generated Rust already contains 3628800
```

A call whose arguments are all literals is replaced by its result; a call with
a runtime argument just runs normally. A const fn is limited to a pure subset
(arithmetic, `if`/`while`, locals, casts, calls to other const fns — no I/O, no
builtins), and violations are reported at the declaration. Anything the
evaluator can't finish — overflow, division by zero, an endless loop (it has a
step budget) — silently falls back to running at runtime. See
[`examples/const_eval.ox`](examples/const_eval.ox).

#### Match arms with blocks

An arm's body is either one expression or a `{ ... }` block of statements. A
block runs its statements in order and its value is its last statement when
that is an expression (otherwise it produces no value, like `print`). Blocks
can assign to variables from the enclosing function, use `return`, `break` and
`continue`, and declare their own `let`s (scoped to the arm):

```
match op {
    Op::Push(n) => { stack = push(stack, n) },
    Op::Add() => {
        let a = stack[len(stack) - 1]
        let b = stack[len(stack) - 2]
        stack = push(slice(stack, 0, len(stack) - 2), a + b)
    },
    n => {
        if n > 50 { return "huge" }
        "small"        # the arm's value
    }
}
```

As with single-expression arms, either every arm produces a value or none
does — the checker rejects a `match` that mixes the two.

### Calling Rust from oxidized (`fn native`)

A `fn native` declaration says "this function is implemented by my Rust host,
not here". It's a signature with no body:

```
fn native engine_spawn(x: Float, y: Float);
fn native world_seed() -> Int;

fn main() {
    print(world_seed())
}
```

The host supplies the implementation. The generated Rust calls it as an
ordinary Rust function, so it needs no wrapper or dynamic dispatch — whatever
signature you declare is the signature the host must provide. This is the
seam for embedding: a game engine, a GPU binding library, an FFI to another
language, or a C API.

The host has to put its natives in one place, a module named
`__oxidized_natives` that re-exports them:

```rust
// in the host crate
pub fn engine_spawn(x: f64, y: f64) { /* ... */ }
pub fn world_seed() -> i64 { 1337 }

pub mod __oxidized_natives {
    pub use super::{engine_spawn, world_seed};
}

pub mod ox { include!("generated.rs"); }  // the transpiled program
```

Rules worth knowing:

- Parameter and return types are checked at call sites exactly like a normal
  function — wrong arity or a mismatched type is a type error, not a runtime
  surprise. **Every param and return type should be annotated**; an unannotated
  one defaults to `DynamicValue`, which won't match a plain Rust signature.
- A native declared `-> Int` is not subject to the "not every path returns a
  value" check, since there's no body to return from.
- The declaration emits no Rust code, so it won't collide with the host's own
  definition of the same name. Calls are emitted as direct Rust calls with the
  declared types.
- A native can only be implemented by the host — oxidized emits nothing for it,
  so `oxidized run` on a file with natives won't link on its own. That's the
  point: use `oxidized build` and hand the `.rs` to your host.
- Names are resolved from the host, so a native can be shadowed by a top-level
  oxidized function of the same name — the duplicate-name check doesn't
  distinguish them. Keep native names distinct.

### Modules

```
# math_utils.ox
fn square(n: Int) -> Int {
    return n * n
}
```

```
# main.ox
import "math_utils.ox"

fn main() {
    print(square(5))
}
```

`import` does textual inclusion — like C's `#include` — splicing the
imported file's top-level declarations into the importing program before
typechecking. Paths are resolved relative to the importing file. Importing
the same file twice (directly or via a diamond) only includes it once, and
import cycles terminate rather than looping forever. This only works through
`oxidized run`/`check`/`build` on a real file — imports can't be resolved
without a file path to resolve them relative to.

There's no per-file namespacing by default — two imported files (or the
same file twice, indirectly) that both declare a function or struct named
`helper` are rejected with a "duplicate top-level name" error naming both
files, rather than silently colliding. Namespacing is opt-in via an alias:

```
# main.ox
import "shapes.ox" as shapes

fn main() {
    let c = shapes::Circle(r: 5)   # qualified struct construction
    print(shapes::area(c))          # qualified function call
    print(c.area())                 # methods still work — see "Methods"
}
```

`import "path" as alias` moves everything that file declares (functions,
structs, enums, and their methods) into its own `alias::` namespace instead
of the shared flat one a plain `import` still uses — so an aliased file's
declarations can freely reuse names that also exist elsewhere in the
program (including the importer's own), without needing the "duplicate
top-level name" check above at all. A reference to something declared in
an aliased file must be written qualified (`alias::Name`); an unaliased
`import` of the same file keeps working exactly as it does today. Reusing
the same alias for two *different* files is itself rejected, the same way
a flat name collision is.

### Builtins

`print(...)` (variadic, space-joins its arguments), `assert(cond[, msg])`,
`range(a, b)` (returns a `List` of `Int`s from `a` up to, not including, `b`),
`len(x)`, `push(list, val)`, `slice(x, start, end)` — the last three work on
both `List` and `String` except `push`, which is list-only.

`len`/`push`/`slice` also generalize to any struct that declares its own
same-named method: `len(s)` (or `s.len()`) calls `s`'s own `len` method
instead of the `List`/`String` builtin whenever `s`'s struct type is known
statically and it declares one — this is the only "collection protocol"
oxidized has; there's no separate trait/interface mechanism, just a struct
opting in by naming a method `len`, `push`, or `slice`.

### Maps

```
fn main() {
    let m = map_set(map_set(map_new(), "a", 1), "b", 2)
    print(len(m))            # 2
    print(map_get(m, "a"))    # 1
    print(map_has(m, "c"))    # false
    print(map_keys(m))        # [a, b]
    print(m)                  # {a: 1, b: 2}
}
```

Maps can also be written as literals: `{"a": 1, "b": {"c": 2}}`, with `{}` for
an empty map. Keys and values are ordinary expressions and a trailing comma is
allowed. A literal is shorthand for the `map_new()`/`map_set` chain below.

`map_new()` makes an empty map; `map_set(m, key, val)`, like `push`, is
functional — it returns a *new* map rather than mutating `m` in place
(`m = map_set(m, key, val)` to grow one in place, matching the
`push`/reassign idiom). `map_get(m, key)` panics if `key` isn't present —
check first with `map_has(m, key)`. `map_remove(m, key)` (also functional)
and `map_keys`/`map_values` (both return a `List`) round it out. A key can
be an Int, Float, String, Bool, `None`, a List or tuple, a struct, or an enum
value (see the key rules below). Backed by a hash index (see "Map internals" below): `map_get`/`map_has`/
`map_set`/`map_remove` and `m[key]` are O(1) on average.

A map also takes **index syntax**: `m[key]` reads (panicking on a missing key,
like `map_get`), and `m[key] = v` / `m[key] += 1` write — inserting the key
when it is new — exactly like assigning into a list element, including nested
(`m["xs"][0] = 9`, `self.counts["a"] += 1`).

#### Map internals and key rules

A map is a hash index over an insertion-ordered entry table, shared
copy-on-write like a list: passing or copying a map is O(1), and the first
write to a shared map copies it (maps keep value semantics). Iteration
(`map_keys`, `map_values`, printing) is in insertion order; overwriting a key
keeps its position, and removing then re-adding a key moves it to the end.
`m = map_set(m, k, v)` and `m = map_remove(m, k)` update in place, so a build
loop is linear.

Two maps are `==` when they bind the same keys to equal values, whatever order
the keys were inserted in: `{"x": 1, "y": 2} == {"y": 2, "x": 1}` is `true`
(so a struct holding such a map compares the same way). Printing and iteration
still show insertion order.

Keys are compared by a canonical form, not by `==`:

- Int, String, Bool, `None`, lists, tuples, structs (type name + every field)
  and enum values (type + variant + payload) are equal when their contents are.
- Float keys use **exact** equality (the `1e-9` tolerance of `==` cannot back
  a hash), so `0.1 + 0.2` and `0.3` are different keys. A float with an
  integral value is the same key as that Int (`m[3.0]` is `m[3]`, `-0.0` is
  `0`). A **NaN key panics**.
- A struct key ignores a user-defined `__eq__`; a Map or function used as a key
  panics.

```
fn main() {
    let m = map_new()
    m[(1, "a")] = "tuple"
    m[3.0] = "three"
    m = map_set(m, "x", 1)
    m = map_remove(m, "x")
    m = map_set(m, "x", 2)
    print(m[(1, "a")], m[3], len(m))   # tuple three 3
    print(map_keys(m))                 # [(1, a), 3.0, x]
}
```

### Math and string builtins

Math: `abs(x)`, `min(a, b)`, `max(a, b)` (all preserve `Int`-vs-`Float`,
promoting to `Float` when either argument is one), `sqrt(x)`, `pow(base,
exp)` (both always `Float`), `floor(x)`, `ceil(x)`, `round(x)` (all three
always `Int`).

String: `upper(s)`, `lower(s)`, `trim(s)`, `split(s, sep)` (returns a
`List` of `String`s), `join(list, sep)` (space-of-any-values — like
`print`, each element is stringified before joining), `contains(x, val)`
(works on a `String`, substring — or a `List`, membership), `starts_with(s,
prefix)`, `ends_with(s, suffix)`, `replace(s, old, new)`, `chars(s)` (a `List` of
one-character `String`s), `ord(c)` / `chr(n)` (a one-character `String`'s
Unicode code point, and back), `index_of(x, needle)` (position of the first
matching element of a `List` or substring of a `String`, or `-1`).

Lists: `sort(xs)` returns a new list in ascending order (Ints and Floats
together, Strings, Bools, structs of one type, one enum's values in declaration order, or lists/tuples element by element — mixed kinds panic), `sort_by(xs, cmp)` orders by
`cmp(a, b)` returning a negative, zero or positive `Int`, `reverse(x)` works on
a `List` or `String`, and `sum(xs)` adds up a list of numbers (`0` when empty; mixing Ints and Floats gives a Float).
None of them modify their argument.

Bits: `bit_and(a, b)`, `bit_or(a, b)`, `bit_xor(a, b)`, `bit_not(a)`,
`shl(a, n)`, `shr(a, n)` (`n` in `0..63`), all on `Int`s.

Like every builtin, a name here yields to a function or variable of the same
name that you declare yourself (`fn sum(a, b)` is fine).

### Error handling

```
fn safe_average(total, count) {
    return match checked_div(total, count) {
        Result::Ok(avg) => avg,
        Result::Err(msg) => 0
    }
}

fn main() {
    print(safe_average(10, 2))    # 5
    print(safe_average(10, 0))    # 0 — division by zero, handled instead of panicking

    let n = parse_int("42")
    print(unwrap(n))              # 42
    print(unwrap_or(parse_int("nope"), -1))    # -1
}
```

`Result` is a built-in enum (`Ok(value)` / `Err(message)`) — no declaration
needed, just `Result::Ok(...)`/`Result::Err(...)` and ordinary `match`
against it, exhaustiveness-checked the same as any other enum. A handful of
stdlib functions that can genuinely fail return one instead of panicking:
`parse_int(s)`/`parse_float(s)` (bad input), `checked_div(a, b)` (division
by zero), `map_try_get(m, key)` (missing key, the non-panicking
counterpart to `map_get`). `is_ok(r)`/`is_err(r)` check which variant a
`Result` is without a full `match`; `unwrap(r)` returns the `Ok` payload or
panics with the `Err` message; `unwrap_or(r, default)` returns the `Ok`
payload or `default`.

This is deliberately scoped: most panic points (`index`, `map_get`, `as_i64()`
on the wrong variant, ...) still panic exactly as before; the fallible
counterparts listed below exist for the common ones.

#### Propagating errors with `?`

```
fn parse_all(text) {
    let total = 0
    for part in split(text, ",") {
        let n = parse_int(trim(part))?      # Ok(v) -> v, Err(e) -> return Err(e)
        total = checked_add(total, n)?
    }
    return Result::Ok(total)
}

fn main() {
    print(parse_all("1, 2, 3"))      # Ok(6)
    print(parse_all("1, x, 3"))      # Err(cannot parse "x" as an Int)
    let n = parse_all("4,5")?        # `?` in main: an Err ends the program
    print(n)
    let m = parse_all("4,oops")?
    print("never printed")
}
```

`expr?` is postfix and works anywhere an expression does (nested in calls,
arithmetic, loops, `match` arms, methods, string interpolation). If `expr`
is `Result::Ok(v)` the whole expression is `v`; if it is `Result::Err(e)`
the enclosing function immediately returns `Result::Err(e)`. It is sugar for
`match expr { Result::Ok(v) => v, Result::Err(e) => { return Result::Err(e) } }`.

- A function that uses `?` should return `Result::Ok(..)`/`Result::Err(..)`
  itself; falling off its end returns `None`, as for any untyped function.
- `?` on an expression the checker knows is not a Result (an `Int`, a
  struct, a non-`Result` enum, ...) is a compile error. Where the type isn't
  known statically the check happens at run time (a panic).
- `?` is rejected outside a function body and inside a closure
  (`fn(x) { ... }`): its `return` would only leave the closure, so `match`
  on the Result there instead. A closure may of course call functions that
  use `?`.
- **`main`**: `?` is allowed (and `return Result::Err(..)`/`Result::Ok(..)`).
  When an `Err` escapes `main`, the program prints `error: <message>` to
  stderr and exits with status 1; an `Ok`/falling off the end exits 0.
  `main` still can't return any other value.
- `Ok(x)` and `Err(e)` are shorthand for `Result::Ok(x)` / `Result::Err(e)`, in expressions and in
  `match` patterns (`Ok(v) => ..., Err(e) => ...`). They take exactly one value, and both names
  stay reserved. `unwrap_err(r)` returns an `Err`'s payload (and panics on an `Ok`).
- The `Err` payload of a *builtin* is always a String; your own `Err(..)` may carry any value
  (a Map such as `Err({"code": 404})` works, and `?` propagates it unchanged).

Fallible counterparts of panicking functions (all return a `Result`):
`try_index(xs, i)` (List/Tuple/String; negative or past the end is `Err`),
`try_slice(xs, a, b)` (List/String; unlike `slice` it does not clamp),
`try_ord(s)`, `try_chr(n)`, and the overflow-checked `checked_add(a, b)`,
`checked_sub(a, b)`, `checked_mul(a, b)` (alongside the existing
`checked_div`). Helpers for working with a `Result`: `map_err(r, f)` rewrites
the message of an `Err` with `f(msg)`; `ok_or(v, msg)` turns `None` into
`Err(msg)` and anything else into `Ok(v)`; `unwrap_or_else(r, f)` gives the
`Ok` payload or `f(msg)`. Like every builtin they yield to a user function
of the same name.

### I/O and data standard library

Files, environment, time, JSON, text helpers and a tiny HTTP client, all in
plain Rust inside the generated program (no external crates). Every fallible
builtin returns the built-in `Result` (`Ok(value)` / `Err(message)`) instead
of panicking; passing the wrong *type* (say a number as a path) is still a
runtime type error, like the other builtins.

```
fn main() {
    let path = "/tmp/ox_readme_demo.txt"
    write_file(path, "one two\ntwo three\n")
    append_file(path, "three three\n")
    match read_file(path) {
        Result::Ok(text) => print(len(split_lines(text))),        # 3
        Result::Err(e) => print("failed: {e}")
    }
    remove_file(path)
    print(file_exists(path))                                      # false

    let doc = unwrap(json_parse("{{\"name\": \"ox\", \"tags\": [1, 2.5, null]}}"))
    print(doc["name"])                                            # ox
    print(unwrap(json_stringify(doc)))                            # {"name":"ox","tags":[1,2.5,null]}
    print(is_err(json_parse("[1,")))                              # true

    print(pad_left("7", 3, "0") + "|" + pad_right("ab", 4, ".") + "|")   # 007|ab..|
    print(format_float(3.14159, 2))                               # 3.14
    print(unwrap_or(env("OX_SURELY_UNSET"), "default"))           # default
}
```

| Builtin | Result |
|---|---|
| `read_file(path)` | `Ok(text)`; `Err` on missing file / invalid UTF-8 |
| `write_file(path, text)`, `append_file(path, text)` | `Ok(None)` (append creates the file) |
| `file_exists(path)` | `Bool` |
| `list_dir(path)` | `Ok(sorted list of names)` |
| `remove_file(path)` | `Ok(None)`; refuses directories |
| `make_dir(path)` | `Ok(None)`; creates parents too (`mkdir -p`) |
| `env(name)` | `Ok(value)`, `Err` if unset (`unwrap_or(env("X"), "d")`) |
| `exit(code)` | flushes output, ends the process with `code` |
| `now_ms()` / `mono_ms()` | wall-clock ms since the Unix epoch / monotonic ms since first call |
| `sleep_ms(n)` | blocks `n` ms (`n <= 0` returns at once) |
| `json_parse(text)` | `Ok(value)`: objects become Maps (key order kept, duplicate key: last wins), arrays Lists, integers `Int`, other numbers `Float`, `null` is `None`. Strict RFC 8259; the `Err` message has line and column. Nesting deeper than 200 is an `Err` |
| `json_stringify(v)`, `json_pretty(v)` | `Ok(text)` (pretty: 2-space indent). Maps, Lists, Tuples and Structs (as objects) work; non-String map keys, NaN/infinity, enums and functions are `Err` |
| `split_lines(s)` | lines without `\n` / `\r\n`; `""` gives `[]` |
| `pad_left(s, width, pad)`, `pad_right(...)` | pads by characters (a multi-char `pad` cycles) |
| `repeat(s, n)`, `trim_start(s)`, `trim_end(s)` | as named (`n <= 0` gives `""`) |
| `format_float(x, digits)` | fixed decimals (Int accepted); `digits` clamped to 0..100 |
| `http_get(url)` | `Ok(Map)` with `status` (Int), `headers` (Map, lower-cased names) and `body` |
| `http_serve(port, handler)` | Serves HTTP/1.1 on `127.0.0.1:port`, blocking. `handler(req)` receives the request and returns a response. Untyped handlers get a Map `{method, path, query, headers: Map, body}` and return a String (sent as 200) or a Map `{status, body, headers}`. For compile-time field checking, annotate the handler as `fn handle(req: Request) -> Response { ... }` — `Request` has fields `method`, `path`, `query`, `headers` (Map), `body`; `Response` has `status`, `body`, `headers` (Map), all required except `status` defaults to 200. User-defined structs with the same names shadow the built-in ones. `Err` only if the port can't be bound |
| `http_serve(port, handler)` | Serves HTTP/1.1 on `127.0.0.1:port`, blocking. `handler(req)` gets a Map `{method, path, query, headers, body}` and returns a String (sent as 200) or a Map `{status, body, headers}`. `Err` only if the port can't be bound |
| `http_serve_pool(port, workers, handler)` | Like `http_serve`, but `workers` (1..=64) threads run the handler **in parallel**. `handler` is any function value with one parameter: a named `fn` or a closure. Every worker calls the same function, so values it captured are shared (read-only captures are free; for mutable state use `shared_update` or `with_lock`). Returns `Err` for a bad port/worker count or a bind failure |
| `with_lock(name, f)` | Runs `f()` while holding the process-wide lock `name` and returns its result; released even if `f` panics. Wrap read-modify-write sections of shared files in it when using a pool. Not re-entrant: the same name inside `f` deadlocks |
| `shared_get(name)` / `shared_set(name, value)` | Read / write a named in-memory cell shared by every thread of the process. `shared_get` of a never-set cell is `None`. Each cell has its own lock, but a separate get then set is NOT atomic (two workers can read the same value) |
| `shared_update(name, f)` | Atomic read-modify-write: calls `f(current)` while holding the cell's lock, stores the result and returns it. 64 concurrent increments through it all land; the same increments written as `shared_get` + `shared_set` lose most (8 of 64 in the test). `f` must not touch the same cell (deadlock); if `f` panics the old value stays |
| `db_open(path)` | `Ok(handle)` (an Int) for a SQLite database file, created if missing; `":memory:"` is a private in-memory database. `Err` if the SQLite library can't be loaded or the file can't be opened |
| `db_exec(db, sql, params)` | Runs SQL; `Ok(rows changed)`. `?` placeholders are bound from the List `params` (Int, Float, String, Bool as 0/1, `None` as NULL); the count must match. Without params `sql` may be a script of several statements |
| `db_query(db, sql, params)` | `Ok(List)` of row Maps, column name to value: INTEGER is Int, REAL is Float, TEXT is String, NULL is `None`, BLOB is lowercase hex text. Exactly one statement |
| `db_last_insert_id(db)`, `db_close(db)` | `Ok(rowid)` / `Ok(None)`. A closed or unknown handle is an `Err`, never a crash |
| `route_match(pattern, path)` | `Ok(Map)` of params or `Err("no match")`. `:name` binds one (percent-decoded) segment, a final `*` binds the rest under `"*"`; empty segments are ignored |
| `query_parse(query)` | Map of decoded String values from `a=1&b=x%20y` (`+` is a space; no `=` gives `""`; last duplicate wins) |
| `cookie_parse(header)` | Map of decoded cookie values from a `Cookie` header (`a=1; b=2`); pairs without `=` are skipped, first duplicate wins |
| `sha256(s)` | 64-char lowercase hex SHA-256 of the UTF-8 bytes |
| `hmac_sha256(key, msg)` | hex HMAC-SHA256 (RFC 2104/4231). Use it to sign cookies and tokens |
| `const_time_eq(a, b)` | `Bool`; compares without stopping at the first difference, for MACs and tokens |
| `random_hex(n)` | `2n` hex chars (n in 0..=4096) from OS-seeded randomness hashed with SHA-256, a clock and a counter. Good for session ids and CSRF tokens; not a vetted CSPRNG for key material |
| `sort_by_key(list, f)` | New list stably sorted by the key `f(item)` returns; keys must be all numbers or all Strings (anything else is a clean runtime error naming `sort_by_key`). `sort`, `sort_by(list, cmp)` and `reverse` already exist |
| `time_parts(ms)` | UTC breakdown of milliseconds since the Unix epoch as a Map: `year month day hour minute second ms weekday` (0 = Sunday) `yearday` (1-based). Works before 1970. UTC only, no time zones |
| `time_format(ms, fmt)` | Formats `ms` (UTC): `%Y %y %m %d %e %H %M %S %3f %j %a %A %b %B %%`; an unknown `%x` is left as-is |
| `time_parse_iso(s)` | `Ok(ms)` for `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS[.fff]Z` (fraction truncated to ms), `Err(message)` for anything malformed or out of range (month 13, Feb 30, hour 24 ...). Example: `time_format(unwrap(time_parse_iso("2000-02-29T12:00:00Z")), "%a %d %b %Y")` is `Tue 29 Feb 2000` |
| `random_hex(n)` | `2n` hex chars (n in 0..=4096) from the operating system CSPRNG (`BCryptGenRandom`) on Windows; if that is unavailable it falls back to OS-seeded randomness hashed with SHA-256, a clock and a counter (fine for session ids, weaker for key material) |

Deliberate limits:

- `http_get` is a blocking HTTP/1.1 GET over `std::net::TcpStream`: **plain
  `http://` only, no TLS** (`https://` URLs return an `Err` saying so), no
  redirects, no IPv6 literals, 20 s connect/read timeouts, bodies up to
  64 MiB; it understands `Content-Length`, chunked and read-until-close bodies.
- `http_serve` does socket I/O on a thread per connection (256 at once, then 503) but runs the
  handler on the calling thread, one request at a time, because values are `Rc`-based. A handler
  panic becomes a 500 and the server keeps going. Localhost only, no TLS, no keep-alive; `exit(n)`
  in a handler stops the server. Unavailable under `--wasm`.
- Typed handlers: `fn handle(req: Request) -> Response` is checked at `oxidized check` time (`req.metod` is a located error). `Request` is `{method, path, query, headers, body}` and `Response` is `Response(status: Int, body: String, headers: Map)`; both are built in, and a struct you declare with the same name wins. At runtime the request is still a Map, so `req.path` and `req["path"]` both work: `m.key` on any Map reads `m["key"]` (a missing key panics with `no key`). Untyped handlers that index the Map keep working unchanged.
- `http_serve` answers `400` malformed, `408` stalled (10 s idle read, 15 s for headers, 60 s for a body), `413` body over 16 MiB, `431` headers over 64 KiB, `503` over 256 connections. A response header whose value is a List of Strings is sent once per element (`"Set-Cookie": ["a=1", "b=2"]`).
- `http_serve_pool` measured on this machine: 8 concurrent requests that each sleep 500 ms took 4.01 s with `http_serve` and 0.50 s with 8 workers. Workers share the handler closure and `shared_*` cells; a Map or variable changed inside one worker is NOT visible to the others (captures are by value), so mutable shared state goes through `shared_update`, files guarded by `with_lock`, or a database. A handler panic is a 500 and the worker carries on. Each worker reserves a 1 GiB stack (virtual, like `main`), hence the cap of 64.
- **Databases** use the system SQLite library, loaded at run time (no crates, no link step), so programs that never call `db_*` need nothing. It is looked up in this order: the file named by `OXIDIZED_SQLITE_DLL` (used exclusively when set), `sqlite3.dll` on the normal DLL search path, then `%LOCALAPPDATA%\Programs\Python\Python*\DLLs\sqlite3.dll`. A missing library is an `Err` from `db_open` that says how to fix it. Windows only in this build (other targets get an `Err`). Values are always bound parameters, never spliced into the SQL, so `db_exec(db, "INSERT INTO t VALUES (?)", [user_input])` is injection-safe; build SQL text only from constants. `sqlite3_initialize` is called on load because some builds (Python's) crash without it. A busy database waits up to 5 s. Connections are process-wide handles that SQLite serializes, so for `http_serve_pool` open one connection per worker (call `db_open` inside the handler's first use) rather than sharing a handle across transactions.
- `write_file` is atomic: it writes a temp file beside the target, flushes it, then renames it over
  the target, so a crash leaves the old contents rather than a truncated file.
- Under `--wasm` the file, env, time and JSON builtins work, but WASI has no
  working directory: only **absolute** file paths resolve (the runner
  preopens `/`). `http_get` returns an `Err` mentioning wasm. `sleep_ms`
  and the clocks depend on the WASI host.
- Files are read and written whole as UTF-8 text; there are no file handles,
  binary I/O, `stat`, recursive removal or POST requests.
- Like every builtin, a user function or variable with the same name (e.g.
  your own `fn repeat`) takes priority.

### Comments

Both `#` and `//` start a line comment; there's no block-comment syntax.

### Numbers

Float literals can use scientific notation (`1e20`, `2.5e-3`, `1E+6`).
Integer overflow and division by zero both panic rather than wrapping or
returning a sentinel.

## Formatter and editor support

### `oxidized fmt`

```
oxidized fmt file.ox            # print formatted source to stdout
oxidized fmt --write file.ox    # rewrite in place (-w)
oxidized fmt --check file.ox    # exit 1 if not already formatted
oxidized fmt -                  # read stdin, write stdout
```

The formatter is a token-stream layout normalizer, not an AST printer: the lexer
discards comments, so printing from the AST would lose `#` / `//` comments. It keeps
every token (strings and numbers byte for byte) and your line breaks, collapses blank-line
runs to one, re-indents (4 spaces per open `{ ( [`), normalizes spacing, and ends the file
with a single newline. Before returning, the output is re-lexed and must yield the
identical token stream; otherwise formatting is refused. Programs that do not parse are
reported (exit 2), never reformatted. It is idempotent, and tests
(`tests/tooling_tests.rs`) check on every file in `examples/` and `tests/programs/` that
`fmt(fmt(x)) == fmt(x)` and that the formatted program prints byte-identical output.
Limit: it does not re-wrap long lines or move line breaks.

### VS Code

The extension (syntax highlighting, snippets, `Format Document` via `oxidized fmt -`;
setting `oxidized.path`) lives in the separate `oxidized-vscode` package.

## Examples

See [`examples/`](examples/): `fizzbuzz.ox`, `structs.ox`, `higher_order.ox`,
`interpolation.ox`, `tuples.ox`, `traits.ox`, `recursive.ox`, `operators.ox`,
`const_eval.ox`, and `modules/` (a two-file `import` example). Run any of them
with `oxidized run examples/<name>.ox`.

## Deployment

For production use, see [`docs/DEPLOY.md`](docs/DEPLOY.md) for:
- Running behind Caddy (reverse proxy with automatic HTTPS)
- Windows Task Scheduler setup for persistent services
- Building once and running precompiled binaries
- Known limitations (no TLS, keep-alive, or file logging yet)

## Testing

```sh
cargo test
```

Beyond the suite, two tools hunt for compiler bugs:

- `FUZZ_ROUNDS=50000 cargo test --release --test fuzz` — feeds random and
  mutated programs through lex → parse → check → transpile; the compiler must
  return `Ok` or `Err`, never panic.
- `python3 tools/soak.py 300` — mutates the examples and reports every program
  the compiler *accepts* but `rustc` then rejects (a checker gap). Run it after
  changing the checker or the transpiler; a clean run prints no problems.
- `python3 tools/probes/run.py` — runs ~160 hand-written adversarial programs
  (call forms, closures, patterns, maps, overflow, stdlib, ...) against
  `target/release/oxidized`, each with its expected output or error. Add a
  probe set as a new `.py` file beside it.

Unit tests live alongside each module (`src/*.rs`); `tests/integration.rs`
and `tests/cli.rs` are true end-to-end tests that go all the way through
`rustc` and execute the resulting binary. Clear `/tmp/ox_integration`,
`/tmp/ox_cli_tests`, and `/tmp/oxidized_run` first if you're re-running after
a failed run left stale generated files behind.

### Generic impls, bounds on structs and methods, qualified names

```
import "lib.ox" as g

struct P { n: Int }
impl g::Greeter for P {                 # a trait from an aliased import
    fn greet(self) -> String { return "p" + str(self.n) }
}

trait Shape {
    fn area(self) -> Int
    fn double(self) -> Int { return self.area() * 2 }   # default
}
struct Sq { s: Int }
impl Shape for Sq {
    fn area(self) -> Int { return self.s * self.s }
}
struct Slot<T: Shape> { item: T }        # bound on a struct type parameter
struct Cell<T> { v: T }
impl Cell<T> {                           # generic impl block
    fn get(self) -> T { return self.v }
    fn tag<U>(self, u: U) -> U { return u }   # method's own type parameter
}
struct Ledger { total: Int }
impl Ledger {
    fn add<S: Shape>(self, x: S) -> Int { return self.total + x.area() }
}

fn main() {
    print(g::Pt(x: 3).greet())           # qualified struct construction
    print(Slot(item: Sq(s: 3)).item.double())
    print((fn(x) { return x + 1 })(5))   # immediately-invoked lambda
}
```

- Qualified `alias::Name` works in impl headers, bounds and annotations.
- Bounds on struct parameters are checked at construction (and on field
  types); bounds on a method's own parameters at each call.
- A trait default body is checked once against the trait alone (it may call
  only methods the trait declares), even if every impl overrides it, and an
  error in it is reported once rather than once per impl.
- Limits: generic-impl consistency checking is as lenient as for generic
  functions; closures still capture by value (see Known limitations).

## Known limitations

- Recursion runs on a 1 GiB stack (hundreds of thousands of frames); unbounded
  recursion stops with a `recursion limit exceeded` panic (exit code 101) after a
  few seconds. Under `--wasm` there are no threads, so the default (much
  smaller) stack applies and the guard is off.
- Closures (see "Closures" above) capture by value at each call to the
  enclosing function — mutating a captured variable persists only within
  that one closure's own lifetime (and anything nested inside it), never
  back to the original or across separately-constructed closures. Closures never share a mutable
  capture with the enclosing scope: an opt-in shared-mutable mode would need
  reference cells and a second capture rule beside the documented by-value one,
  so it was deliberately not added.
- Struct methods use static dispatch only, and only work when the
  receiver's struct type is statically known (see "Methods" above).
- Pattern matching (see "Nested patterns, struct-style variants and guards"):
  coverage is checked only when the scrutinee's enum type is statically
  known, a struct-style variant is stored positionally (so it prints like a
  tuple-style one), and there are no or-patterns (`A | B`), range patterns,
  or `x @ pattern` bindings.
- Imports are flat text-inclusion by default, with per-file namespacing
  available opt-in via `import ... as alias` (see "Modules" above) — an
  unaliased import still just detects a colliding name rather than
  resolving it.
- Generics (see "Generics" above) are checker-level leniency, not real
  static Rust generics — there's no cross-call unification, bounds are
  enforced at call/construction sites but not inferred or unified.
- The "collection protocol" (see "Builtins" above) is just three builtins
  (`len`/`push`/`slice`) special-cased to also check for a same-named
  struct method — there's no way for a struct to opt into any other
  builtin or operator this way.
- `Map` (see "Maps" above) is hash-indexed (O(1) average operations), but keys
  compare exactly, not with `==`'s float tolerance; NaN, Map and function keys
  panic and a struct key ignores a custom `__eq__`.
- Error handling (see "Error handling" above) is a built-in `Result` enum,
  a postfix `?` for propagating it, and a small set of fallible stdlib
  functions (`parse_int`, `try_index`, `try_slice`, `checked_*`, ...). Other
  panic points (plain indexing, `map_get`, a type mismatch, ...) still panic;
  `?` only works in named functions and methods, not in closures; the `Err`
  payload is always a String (no custom error types or `From` conversion).
- Arithmetic operator overloading covers `+ - * /` and unary `-`
  (dispatched on the left operand); comparisons overload through `__eq__` and `__lt__` only.
- A tuple's size is checked at compile time against a literal or an
  annotation, but a tuple returned from a call is only checked when it is
  destructured, at runtime.
- `read_line()` returns `None` at end of input (and `""` for an empty line).
- The checker is deliberately lenient about untyped values: it catches type
  errors it can see (annotations, literals, declared signatures) but a wrongly
  typed *unannotated* value is still found at runtime.

### Build cache and optimisation

`run`, `build` and `test` cache the compiled binary under `$TMPDIR/oxidized_cache`,
keyed on the generated Rust, the `rustc` version and the opt level, so re-running
unchanged code skips `rustc` entirely (~0.6 s → ~0.05 s). Set `OXIDIZED_NO_CACHE=1` to disable it.
`-O` / `--release` right after the subcommand (or `OXIDIZED_OPT=1`) compiles with `-C opt-level=3`:
`oxidized run -O prog.ox`.
