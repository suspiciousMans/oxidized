
const fn fib(n: Int) -> Int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
fn fib_rt(n: Int) -> Int {
    let a = 0
    let b = 1
    for i in 0..n { let t = a + b; a = b; b = t }
    return a
}
fn main() {
    print(fib(20))
    let n = 20
    print(fib(n) == fib_rt(n))
}
