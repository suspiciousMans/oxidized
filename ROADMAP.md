# Oxidized Language — Development Roadmap

Triaged by model fit and implementation complexity. Last updated: October 2026. **All 13 items are complete** — each entry below records what was built and any deliberate limits.

## Quick Reference

### Effort by Model (All 13 Items)

| Model | Phase 1 | Phase 2 | Phase 3 | Total | Testing/Integration | Real Time |
|-------|---------|---------|---------|-------|---------------------|-----------|
| **Haiku** | 8-12.5 hrs | 9-12 hrs | 33.5-49.5 hrs | **50.5-74 hrs** | ~5-10 hrs | ~55-84 hrs |
| **Sonnet** | 6-8.8 hrs | 6-7.5 hrs | 25.5-33 hrs | **37.5-49.2 hrs** | ~5-10 hrs | ~42-59 hrs |
| **Opus** | 4.5-6.8 hrs | 4.5-6 hrs | 20-25.5 hrs | **29-38.2 hrs** | ~5-10 hrs | **34-48 hrs** |

**Savings:** Opus is 43-48% faster than Haiku, 22-23% faster than Sonnet.

### Tier Overview

| Tier | Count | Model | Haiku Time | Sonnet Time | Opus Time |
|------|-------|-------|-----------|------------|-----------|
| **Phase 1** (Haiku) | 6 | Best: Haiku | 8-12.5 hrs | 6-8.8 hrs | 4.5-6.8 hrs |
| **Phase 2** (Sonnet) | 3 | Best: Sonnet | 9-12 hrs | 6-7.5 hrs | 4.5-6 hrs |
| **Phase 3** (Opus) | 4 | Best: Opus | 33.5-49.5 hrs | 25.5-33 hrs | 20-25.5 hrs |

---

## Phase 1: Haiku (Quick Wins)

**Duration:** ~10-15 hours | **Risk:** Very Low | **Can run in parallel**

These are pure plumbing exercises with zero architectural risk.

### 1. Unary minus on floats
- **Effort:** 30 min
- **Risk:** Very Low
- **Status:** ✅ Already implemented
- **What:** Fix parsing of `-5.0` — currently likely fails as a grammar edge case
- **Why:** Common literal form, easy test case
- **Implementation:** Test case first, then fix parser or transpiler's unary minus + float handling
- **Status:** ✅ Done

### 2. Typecheck error spans (PRIORITY)
- **Effort:** 1 hour
- **Risk:** Low
- **Status:** ✅ Already implemented
- **What:** Wire line/col information through to checker diagnostics so errors report *where* they are
- **Why:** Unblocks better error messages everywhere; lexer/parser already compute positions
- **Implementation:** Add `span` field to diagnostic struct, thread through checker, format in output
- **Status:** ✅ Done
- **Unlocks:** Phase 2 item #3 (Better error messages)

### 3. Transpiler output quality
- **Effort:** 2-3 hours
- **Risk:** Low
- **What:** Remove unnecessary parentheses, reduce defensive cloning in generated Rust
- **Why:** Every generated file has 3+ rustc warnings; improves readability without changing semantics
- **Implementation:** Search `src/transpiler.rs` for paren/clone generation patterns, apply targeted rewrites
- **Status:** ✅ Done
- **Notes:** This is cosmetic but real — current output is functionally correct but syntactically noisy
- **As built:**
  - Every binary expression is parenthesised when spliced into a parent; the
    *outermost* redundant parens are stripped only where nothing can be
    affected — `return`/`let`/assignment values, call arguments, `if`/`while`
    conditions, `match` arm bodies. (An earlier version dropped parens by
    looking only at an expression's own operands and miscompiled
    `(a + b) * c`; a regression test now pins precedence.)
  - Generated functions carry `#[allow(...)]` for lints that don't apply to
    generated code, and a test compiles every program in `examples/` and
    `tests/programs/` with rustc, failing on any warning.
  - Defensive cloning: a value read inside a loop is now cloned (it used to be
    *moved*, a use-after-move rustc error), and `xs = push(xs, v)` appends in
    place — the `list_ops` benchmark went from ~2.3 s to ~3 ms. Other clones
    remain: a read of a non-`Copy` value used more than once is still cloned.

### 4. WASM CLI args + stdin
- **Effort:** 1-2 hours
- **Risk:** Low
- **What:** Add `args()` and `read_line()` builtins for WebAssembly programs under Node WASI
- **Why:** Makes WASM programs less of toys, more practically useful
- **Implementation:** Add builtins to transpiler runtime header, test under Node with WASI
- **Status:** ✅ Done
- **Depends on:** WASM support (already implemented)
- **As built:** `args()` returns the program path followed by whatever follows
  the file on `oxidized run file.ox a b` (native and `--wasm` alike);
  `read_line()` returns the line without its newline, or `None` at end of input
  so a read loop can stop. Both are covered by CLI tests.

### 5. Benchmark suite
- **Effort:** 2-3 hours
- **Risk:** Low
- **What:** Harness for measuring transpile speed, binary size, runtime performance
- **Why:** Establish baseline, catch regressions, inform optimization priorities
- **Implementation:** Write representative `.ox` programs, measure via `time` and `size`, track in CI
- **Status:** ✅ Done
- **As built:** `python3 benchmarks/run.py` (transpile / rustc / run time and
  binary size per program, written to `benchmarks/results.json`).

### 6. Fuzz testing
- **Effort:** 1-2 hours (initial), ongoing
- **Risk:** Low
- **What:** Use cargo-fuzz to find crashes on random lexer/parser/transpiler input
- **Why:** Robustness; catch edge cases before they become real bugs
- **Implementation:** Target lexer, parser, and transpiler with fuzzer, add to CI
- **Status:** ✅ Done

---

## Phase 2: Sonnet (Isolated Features)

**Duration:** ~8-11 hours | **Risk:** Low-Medium | **Run sequentially**

These have design choices but clear, isolated scope. Build on Haiku's foundations.
- **As built:** no `cargo-fuzz` (it needs nightly); instead `tests/fuzz.rs`
  does property-based fuzzing on stable — random token soup and *mutated
  example programs* run through the whole lex → parse → check → transpile
  pipeline, asserting the compiler never panics (`FUZZ_ROUNDS=50000` for a
  long soak) — plus `tools/soak.py`, which finds programs the compiler accepts
  but `rustc` rejects. Between them they found and fixed ~15 checker gaps.

### 1. String interpolation
- **Effort:** 2 hours
- **Risk:** Low-Medium
- **What:** `"hello {name}"` syntax — interpolate variables/expressions into string literals
- **Why:** Common feature, high user value, moderate implementation
- **Implementation:** 
  - Lexer: recognize `{}` inside strings as special
  - Parser: build expression tree inside braces
  - Transpiler: generate Rust string concatenation
- **Status:** ✅ Done
- **Depends on:** Nothing hard; works standalone
- **Unlocks:** Sets foundation for template-like string work
- **As built:** `"hello {name}, {n + 1}"` desugars in the parser to string
  concatenation of `(expr as String)` parts. `{{`/`}}` are literal braces, an
  empty `{}` stays literal, and the interpolated expression may itself contain
  string literals (`"{map_get(m, "k")}"`) — the lexer copies a `{...}` through
  verbatim so nesting works.

### 2. Tuples
- **Effort:** 3-4 hours
- **Risk:** Medium
- **What:** First-class tuple type `(Int, String, Bool)` with destructuring in patterns
- **Why:** Enables multi-value returns, pattern matching on groups; small, contained feature
- **Implementation:**
  - Add `Tuple(Vec<Type>)` to AST Type enum
  - Parser: recognize `(expr, expr, ...)` as tuple literal
  - Typecheck: validate tuple construction and destructuring
  - Transpiler: emit Rust tuples
  - Patterns: extend match to destructure tuples
- **Status:** ✅ Done
- **Depends on:** Pattern matching (already exists for enums, reuse)
- **Notes:** Good foundation feature; enables cleaner multi-value returns
- **As built:** `(a, b)` literals (`(a,)` for one element), `(Int, String)`
  types in parameters/returns/lets/struct fields, positional access `t.0` /
  `t[0]` (`n.0.1` nests), destructuring `let (a, (b, _)) = t`, and tuple
  patterns in `match` (literals, names, `_`, nested tuples). A tuple is a
  `DynamicValue::Tuple` at runtime and prints `(1, a)`. Sizes are checked at
  compile time against literals and annotations; a tuple coming out of a
  function call is checked when destructured.

### 3. Better error messages
- **Effort:** 3-4 hours
- **Risk:** Low
- **What:** Add context, suggestions, and clarity to all diagnostics
- **Why:** Dramatically improves developer experience
- **Implementation:**
  - Audit all error paths in lexer, parser, typecheck
  - Add source context (show the line, underline the problem)
  - Write suggestions for common mistakes (e.g., "did you mean X?")
  - Use spans from Phase 1 item #2
- **Status:** ✅ Done
- **Depends on:** Typecheck error spans (Phase 1 #2)
- **Examples:**
  - Instead of: `type mismatch: 'x' is annotated 'i32' but assigned String`
  - Better: `error: type mismatch at line 5, col 12\n    let x: i32 = "hello"\n           ^^^       ^^^^^^^\n    expected i32, got String`

---

## Phase 3: Opus (System Work)

**Duration:** ~17-26 hours | **Risk:** High | **Run one at a time**

These require architectural decisions and system-level thinking. Safer after Phase 1-2 stabilize.
- **As built:** every located diagnostic — lex, parse and type errors — is
  printed with the source line and a caret under the offending token, using
  the spans from Phase 1 #2. Messages name Oxidized types (`Int`, not `i64`),
  suggest fixes (`did you mean to declare it with let`), and list the arms a
  non-exhaustive `match` is missing.

### 1. Recursive data structures
- **Effort:** 4-5 hours
- **Risk:** High
- **What:** Allow structs to reference their own type: `struct Node { val: Int, next: Node }`
- **Why:** Enables trees, linked lists, real data structures
- **Implementation:**
  - Two-pass type resolution (first pass: collect names, second: resolve fields)
  - Cycle detection (reject infinite recursion like `struct A { b: B } struct B { a: A }`)
  - Handle Rust size/alignment implications (may need `Box` for indirection)
  - Transpiler: generate appropriate Rust types
- **Status:** ✅ Done
- **Depends on:** Struct system (already in place)
- **Design decisions (as built):**
  - Indirection is explicit: `Box<T>` (a new `TypeAnn::Boxed`) is the only
    generic type constructor, legal anywhere a type annotation is, so
    `struct Node { val: Int, next: Box<Node> }` is the shape that works.
  - Two-pass resolution: pass one collects every declared struct/enum/trait
    name, pass two resolves each field's annotation against it — so a field
    may name a struct declared later in the file, or its own struct. An
    unresolvable field type is now an error instead of silently dynamic.
  - Cycle detection follows Rust's rule: a struct that contains itself *by
    value* (`next: Node`, or the mutual `A { b: B } / B { a: A }`) is
    rejected, naming the cycle (`A -> B -> A`); a `Box<...>` edge breaks it.
    Each cycle is reported once.
  - Codegen needs no actual Rust `Box`: a struct value is a
    `DynamicValue::Struct` whose fields already live behind a heap `Vec`, so
    the generated type is finite-sized either way and `Box<T>` maps to
    `DynamicValue`. The marker is what makes the *declaration* checkable.
  - `None` terminates a chain and `x != None` tests for the end.

### 2. Operator overloading
- **Effort:** 3-4 hours
- **Risk:** Medium
- **What:** Let structs define `+`, `-`, `*`, etc. via method dispatch
- **Why:** Makes structs feel natural; enables numeric-like types (Complex, Vector, etc.)
- **Implementation:**
  - Extend parser to recognize operator names (e.g., `fn __add__(self, other: T) -> T`)
  - Checker: validate operator arity/types
  - Transpiler: route `a + b` to `a.__add__(b)` when `a` has that method
  - Precedence/associativity: inherit from operator, not method
- **Status:** ✅ Done
- **Depends on:** Method system (already exists)
- **Design decisions (as built):**
  - **Arithmetic only:** `__add__`, `__sub__`, `__mul__`, `__div__` (binary,
    `self` + one operand) and `__neg__` (unary, `self` only). `==`, `<`,
    `&&`, `%` and the rest keep their built-in meaning for every value, so
    comparison can't be made to lie.
  - Dispatch is on the **left operand** and fully static: `a + b` emits
    exactly what `a.__add__(b)` does, so overloaded operators cost nothing
    over a method call, and an operator method stays callable by name.
  - Precedence and associativity come from the operator, unchanged — the
    parser never sees the overload.
  - Chains work (`a + b + c`): a method's declared struct return type is
    now tracked, so the inner result's type is known to the outer operator.
    This also makes ordinary method chains (`p.twice().twice().x`) resolve.
  - Checker validates both ends: an operator method's declaration must have
    the exact parameter count, the left operand's struct must actually
    define the operator, the right operand must fit the declared parameter
    type, and a struct on the right of a known primitive is rejected rather
    than left to panic at runtime.

### 3. Const evaluation
- **Effort:** 4-6 hours
- **Risk:** High
- **What:** Compile-time function evaluation and constant folding
- **Why:** Performance optimization, cleaner code for constants
- **Implementation:**
  - New `const fn` declaration syntax (or `const` blocks)
  - Separate evaluator that runs at compile time
  - Fold results into AST (compile-time values become literals)
  - Restrict side effects (no I/O, limited builtins)
- **Status:** ✅ Done
- **Depends on:** Nothing hard, but interacts with type system
- **Design decisions (as built):**
  - Syntax: `const fn name(...) { ... }` — `const` is only a prefix on a
    top-level `fn`. There are no `const` *variables*, and the language has
    no globals at all, so "no mutable globals" holds by construction; a
    const fn additionally can't read any name it didn't declare.
  - The const subset: parameters and locals, arithmetic/comparison/logical
    operators, `if`, `while`, `break`/`continue`, `return`, scalar casts,
    and calls to other `const fn`s. Calling a non-const function is
    rejected, which is what rules out every builtin and with it all I/O.
    Violations are reported at the *declaration* (`consteval::violations`,
    called from the checker), not silently ignored.
  - When: every call whose arguments are **all literals** is evaluated,
    bottom-up, so nested calls collapse in one pass. A call with a runtime
    argument is left alone and runs as before.
  - Failure always falls back to runtime, never errors: an overflow, a
    division by zero, a 2M-step budget overrun (a non-terminating const fn
    costs ~0.25s and then gives up), or a depth-128 recursion overrun just
    leaves the call in the AST.
  - Semantics are pinned to the runtime's: same-kind operands only
    (mixed `Int`/`Float` arithmetic panics at runtime, so it isn't folded),
    `checked_*` arithmetic, the runtime's 1e-9 float equality and its
    `is_truthy` rule. Folding may move work earlier, never change a result.
  - A `const fn` is still an ordinary function in the generated Rust, so
    it stays callable at runtime.

### 4. Traits / Interfaces
- **Effort:** 6-8 hours
- **Risk:** High
- **What:** Proper protocol mechanism for defining and implementing contracts
- **Why:** Major expressiveness gain; enables generic algorithms, polymorphism
- **Implementation:**
  - New `trait` declaration syntax
  - `impl Trait for Type` blocks
  - Typecheck: enforce trait method signatures
  - Transpiler: static or dynamic dispatch? (decide based on design)
  - Pattern: struct method dispatch already exists; extend it
- **Status:** ✅ Done
- **Depends on:** Nothing hard, but big change to type system
- **Design decisions (as built):**
  - **Static first, runtime when needed** — a trait impl's methods join the
    struct's one flat method table and transpile to `{Struct}_{method}` free
    functions, exactly like inherent methods. A call whose receiver's struct
    is known is resolved at compile time; one whose receiver isn't (a list
    element, an unannotated parameter) goes through a generated
    `__ox_call_method` that dispatches on the value's struct name — which is
    what lets a function take "any Shape" without trait-object syntax.
  - **Trait bounds on generic functions** — `fn f<T: A + B>(x: T)`
    (`FunctionDef::bounds`). Call sites must pass a struct implementing the
    traits; bodies may call only the bound traits' methods on a `T` value.
    Free functions only; dispatch stays runtime. Generics otherwise keep the
    lenient consistency check.
  - **Default implementations** — a trait method with a body
    (`FunctionDef::is_default`) is copied by `traits::expand_defaults` into
    every `impl Trait for S` that doesn't define it, before the checker runs,
    so the checker and transpiler only ever see ordinary methods. Checked per
    struct (an unused default is unchecked).
  - **Multiple traits per struct: yes**, and they can coexist with an
    inherent `impl Struct` block. Two definitions of the same method name
    for one struct (in any combination of blocks) are rejected, since both
    would emit the same Rust function.
  - Checker enforces: trait/struct both declared, every declared method
    implemented with a matching signature, no extra methods in the impl
    block, no duplicate `impl T for S`.

---

## Time Budgets & Model Selection

### By Available Time

**10 hours:**
- Phase 1 only with Opus (4.5-6.8 hrs model + 2-4 hrs testing) = ~6.5-10.8 hrs real time
- Get: Better diagnostics, cleaner output, WASM input support
- Skip: All features

**20 hours:**
- Phases 1-2 with Opus (8.5-12.8 hrs model + 3-5 hrs testing) = ~11-18 hrs real time
- Get: Better diagnostics, tuples, string interpolation, better errors
- Skip: Major features (recursive structures, traits)

**30-35 hours:**
- All phases with Opus (20-25.5 hrs model + 5-10 hrs testing) = ~25-35 hrs real time
- Get: Everything
- Optimal: Opus for traits (saves 7+ hrs vs Haiku)

**50+ hours:**
- Full roadmap with careful optimization
- Use: Haiku for Phase 1, Sonnet for Phase 2, Opus for Phase 3
- Get: All features, high confidence design, room for iteration

### Model Selection by Task

| Task | Best Model | Why | Time Saving |
|------|-----------|-----|-------------|
| **Phase 1** (bug fixes, quality) | Haiku or Sonnet | All models similar, Haiku is cheap | 10-20% |
| **Phase 2** (tuples, strings, errors) | Sonnet | Good design, fewer mistakes | 25-35% |
| **Phase 3: Recursive structures** | Sonnet | Algorithm design, good enough | 20-30% |
| **Phase 3: Traits** | **Opus** | Type system design, method resolution | **35-45%** |
| **Phase 3: Other (operator overloading, const)** | Sonnet | Moderate complexity, cost-efficient | 25-30% |

**Fastest path (all features in minimal time):**
- Use Opus for traits (saves 7-14 hours vs other models)
- Use Sonnet for recursive structures (good balance)
- Use Haiku/Sonnet for everything else
- Total: ~35-45 real hours (vs 55-84 with Haiku)

## Recommended Sequencing

### Quick Path (Haiku items 1-4, ~5 hours)
If you want immediate wins with zero risk:
1. **Unary minus on floats** (30 min) — one-liner fix
2. **Typecheck error spans** (1 hr) — high value, low effort
3. **Transpiler output quality** (2-3 hrs) — improves every generated file
4. **WASM CLI args + stdin** (1-2 hrs) — makes WASM practical

### Full Phase 1 (Haiku, ~15 hours)
Parallel execution on items 1-6. Establishes solid foundation.

### Medium Path (Phase 1 + Sonnet items 1-2, ~12 hours)
After Phase 1, add string interpolation and tuples. Small, self-contained features.

### Ambitious Path (All of Phase 1 + Phase 2, ~23 hours)
Complete foundation + feature work. Stable checkpoint.

### Long-term (Phase 3, as desired)
Each Opus item is independent; pick based on what matters most (recursive structures unlock real programs; traits unlock polymorphism; const eval is more of an optimization).

---

## Implementation Notes

### Where to Make Changes

- **Lexer:** `src/lexer.rs` — tokenization
- **Parser:** `src/parser.rs` — grammar, AST building
- **AST:** `src/ast.rs` — type definitions
- **Typecheck:** `src/typecheck.rs` — static analysis
- **Const eval:** `src/consteval.rs` — the `const fn` subset rules and the
  compile-time evaluator that folds const calls into literals
- **Transpiler:** `src/transpiler.rs` — Rust codegen
- **Pipeline:** `src/pipeline.rs` — orchestration
- **Tests:** `tests/integration_new_tests.rs` — end-to-end tests

### Testing Strategy

1. **Unit test first:** Test in the relevant module (e.g., lexer tests in `lexer.rs`)
2. **Integration test:** Add end-to-end test in `tests/integration_new_tests.rs`
3. **Example:** Create a `.ox` file in `examples/` showcasing the feature
4. **Run full suite:** `cargo test` before submitting

### CI/Safety

- `cargo test --lib` — unit tests only
- `cargo test` — full suite including integration tests
- Clear `/tmp/ox_integration` and `/tmp/oxidized_run` if stale files block reruns

---

## Known Challenges

### Typecheck Limitations
- The checker is deliberately lenient about *unannotated* values: it catches
  what it can see (annotations, literals, declared signatures, builtin arities)
  but a wrongly typed untyped value is still found at runtime.
- A tuple returned from a call is size-checked when destructured, at runtime.

### Transpiler Limitations
- Values read more than once are still cloned (correct, not minimal).
- Variables can't be named with Rust keywords (`loop`, `type`, ...) — the
  checker says so — but a user function may reuse a runtime name like `max`.

### Design Unknowns
- Resolved for every Phase 3 item — see each item's "Design decisions (as
  built)" above: static-only trait dispatch, `Box<T>` as explicit struct
  indirection, `__add__`-style arithmetic operator methods dispatched
  on the left operand (comparisons: `__eq__`/`__lt__`, runtime-dispatched), and literal-argument-only const folding that falls
  back to runtime on any failure.
- Still open (deliberately out of scope): bounds on struct or method type parameters, and const folding through
  non-literal-but-known values.

---

## Success Criteria

- **Phase 1:** All 6 Haiku items merged; no test failures; generated Rust has fewer warnings
- **Phase 2:** String interpolation + Tuples + Better errors; existing tests still pass; new examples showcase features
- **Phase 3:** Each Opus item is tested end-to-end; design decisions documented in commit messages

---

## Related Files

- `README.md` — language tour and feature overview
- `/home/_l/oxidized/examples/` — reference programs
- `oxidized-language` skill — syntax reference and patterns
- `oxidized` skill — CLI usage
- `oxidized-debug` skill — error diagnosis

---

## Phase 4: Toward a full language (October 2026, round 3)

Every item below was verified by running the real binary, not from agent reports.

| Item | Status | Notes |
|------|--------|-------|
| Native mocking (`mock fn` under `oxidized test`) | DONE | tests/mock_tests.rs (22). Known gaps: signature mismatch surfaces at rustc time, `__oxmock_` prefix can collide (docs/MOCK_AND_BINARY_FRAGILITY.md) |
| HTTP keep-alive | DONE | tests/keepalive_tests.rs; test hangs on the old server |
| Binary I/O (`read_bytes`, `write_bytes`, hex/base64) | DONE | tests/binary_io_tests.rs (26) |
| TLS | NOT BUILT | no crates policy; reverse proxy per docs/TLS.md |
| Cross-platform crypto | DONE on Windows | pure-Rust PBKDF2 fallback checked against Python hashlib; Unix paths (`/dev/urandom`, process-group kill) COMPILE-CHECKED ONLY, never run (no Linux here) |
| Cross-platform SQLite loader | NOT DONE | still LoadLibrary-only in stdlib.rs |
| `oxidized check --json`, `lsp`, `repl`, `doc`, `init` + `ox.toml` packages | DONE | tests/tooling_real_tests.rs (real LSP session), manifest verified by hand; no hover/completion yet |
| Generics checking, typed Result/Option, inference | DONE (v1) | src/types.rs, tests/types_tests.rs (25). See limits below |
| Rc to Arc (shared-memory concurrency) | DONE | DynamicValue is Send + Sync (compile-time asserted). http_serve_pool takes closures; shared_get/set/update. Cost: list push +17%, map +10%, closure call +35%, recursion/struct unchanged (tests/shared_tests.rs) |

### Type system (v1) - what it does and does not do

src/types.rs is a second pass that runs after the category checker accepts a program. It tracks structural types (generic structs/enums/methods/functions with substitution, typed Result/Option incl. `?`, builtin signatures for parse_int/parse_float/unwrap/unwrap_or, inference through let, list literals, match bindings). Anything it cannot prove becomes Any, so it never rejects dynamic code. Verified: 125 existing .ox programs still check clean.

Known limits: unannotated function return types are not inferred (calls to them yield Any); no inference across function boundaries; trait-bounded type parameters are not unified; closures/lambdas are walked but typed Any; errors point at the enclosing statement, not the sub-expression; only a handful of builtins have signatures.

### Bug hunt (October 2026)

Found by probing the real binary, each with a regression test in tests/bughunt_tests.rs: native stack overflow on deep nesting (now: 1 GiB compiler thread, clean error past 5000 nesting levels); exponential type-pass time on nested calls; quadratic lexer (fmt of 56k lines 14s -> 0.1s); quadratic typecheck scope cloning (check of 56k lines 90s -> 0.27s, 224k lines under 1s); local variables now shadow same-named functions; unwrap/unwrap_or/unwrap_or_else accept Option; is_some/is_none; `Option::None()` parses. `OXIDIZED_TIMING=1` prints per-phase check timings.

Known limit: a single expression with many thousands of terms (a + b + c + ...) is still quadratic in the category checker (`category_of` recomputes subtrees): 1,000 terms 0.07s, 8,000 terms 3s. Irrelevant for human-written code.
