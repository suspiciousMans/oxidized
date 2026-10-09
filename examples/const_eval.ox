// Const evaluation — a `const fn` is an ordinary function restricted to a
// pure subset of the language, which lets the compiler evaluate calls to it
// *at compile time* and replace them with the resulting literal. Look at
// the generated Rust (`oxidized build const_eval.ox`) and you'll find the
// numbers below already computed, with no call left to make.
//
// The subset: parameters and locals, arithmetic and comparison, `if`,
// `while`, `break`/`continue`, `return`, scalar casts, and calls to other
// `const fn`s. No I/O, no collections, no structs, and nothing from outside
// the function — a const fn can't even read a name it didn't declare, and
// the language has no globals to mutate in the first place.

const fn square(n: Int) -> Int {
    return n * n
}

const fn factorial(n: Int) -> Int {
    let acc = 1
    let i = 1
    while i <= n {
        acc = acc * i
        i = i + 1
    }
    return acc
}

// Recursion and branching are fine — the evaluator has a step budget, so a
// const fn that never terminates just falls back to running at runtime
// instead of hanging the compiler.
const fn fib(n: Int) -> Int {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

// A const fn may call another one, so these compose; the whole chain
// collapses to a single literal.
const fn hypot_sq(a: Int, b: Int) -> Int {
    return square(a) + square(b)
}

const fn label(n: Int) -> String {
    return "fib(10) = " + n as String
}

// Folding only applies when every argument is a literal. With a runtime
// value, the same function is simply called at runtime — same answer,
// computed later.
fn main() {
    print(square(12))
    print(factorial(10))
    print(fib(20))
    print(hypot_sq(3, 4))
    print(label(fib(10)))

    let n = 7
    print(square(n))
}
