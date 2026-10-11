fn fib(n, memo) {
    if n < 2 { return (n, memo) }
    if map_has(memo, n) { return (memo[n], memo) }
    let (a, m1) = fib(n - 1, memo)
    let (b, m2) = fib(n - 2, m1)
    let r = a + b
    m2[n] = r
    return (r, m2)
}

fn collatz_len(n, cache) {
    if n == 1 { return 1 }
    if map_has(cache, n) { return cache[n] }
    let nxt = if n % 2 == 0 { n / 2 } else { 3 * n + 1 }
    return 1 + collatz_len(nxt, cache)
}

fn gcd(a: Int, b: Int) -> Int {
    if b == 0 { return a }
    return gcd(b, a % b)
}

fn binom(n: Int, k: Int) -> Int {
    if k == 0 || k == n { return 1 }
    return binom(n - 1, k - 1) + binom(n - 1, k)
}

fn main() {
    let (f50, m) = fib(50, map_new())
    print(f50)
    print(len(m))
    let best = 0
    let best_n = 0
    let cache = map_new()
    for n in range(1, 30) {
        let l = collatz_len(n, cache)
        if l > best { best = l; best_n = n }
    }
    print("{best_n} {best}")
    print(gcd(1071, 462))
    print(binom(20, 10))
}
