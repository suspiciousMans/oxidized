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
oxidized run <file.ox>                     # compile and execute, streaming output
oxidized check <file.ox>                   # typecheck only — no .rs file, no rustc
```

`run` and `check` resolve `import` statements relative to the given file.
`build`'s default output path is `<file>.rs` next to the input; pass `-` as
the input to read from stdin (writes transpiled Rust to stdout, and does not
support `import` since there's no file to resolve relative paths against).

`run`/`build` will sometimes print harmless `rustc` warnings (e.g.
"unnecessary parentheses") about the *generated* Rust — the transpiler isn't
trying to produce idiomatic output, just correct output.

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
and its return type is always treated as `()`.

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

`break` and `continue` work inside `while`/`for`; using either outside a loop
is a typecheck error. There's no C-style numeric `for` — use `range(a, b)`
(see Builtins) with a `for` loop instead.

### Operators

Arithmetic: `+ - * / %`. Comparison: `== != < > <= >=`. Logical: `&& || !`,
with real short-circuit evaluation. Unary: `-x`, `!x`.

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

This is higher-order functions (passing already-declared functions around),
**not** closures — there's no anonymous function-literal syntax, so nothing
captures variables from an enclosing scope. Trying to use a *statically
typed* function this way (e.g. one with `-> i32`) is a typecheck error,
since a runtime function value needs a uniform calling convention that a
concretely-typed Rust function doesn't have.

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

### Builtins

`print(...)` (variadic, space-joins its arguments), `assert(cond[, msg])`,
`range(a, b)` (returns a `List` of `Int`s from `a` up to, not including, `b`),
`len(x)`, `push(list, val)`, `slice(x, start, end)` — the last three work on
both `List` and `String` except `push`, which is list-only.

### Comments

Both `#` and `//` start a line comment; there's no block-comment syntax.

## Examples

See [`examples/`](examples/): `fizzbuzz.ox`, `structs.ox`,
`higher_order.ox`, and `modules/` (a two-file `import` example). Run any of
them with `oxidized run examples/<name>.ox`.

## Testing

```sh
cargo test
```

Unit tests live alongside each module (`src/*.rs`); `tests/integration.rs`
and `tests/cli.rs` are true end-to-end tests that go all the way through
`rustc` and execute the resulting binary. Clear `/tmp/ox_integration`,
`/tmp/ox_cli_tests`, and `/tmp/oxidized_run` first if you're re-running after
a failed run left stale generated files behind.

## Known limitations

- No closures with variable capture — only named-function references (see
  "Functions as values" above).
- No struct methods, generics, enums, or pattern matching.
- Imports are flat text-inclusion with no per-file namespacing; two imported
  files defining the same name collide exactly as if pasted together by
  hand.
- `push`/`slice` are list/string-only; there's no general collection
  protocol.
- Diagnostics have source locations for lex/parse errors but not (yet) for
  typecheck errors.
