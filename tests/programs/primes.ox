
fn is_prime(n: Int) -> Bool {
    if n < 2 { return false }
    let i = 2
    while i * i <= n {
        if n % i == 0 { return false }
        i = i + 1
    }
    return true
}
fn main() {
    let found = []
    for n in 0..50 { if is_prime(n) { found = push(found, n) } }
    print("{len(found)} primes: {found}")
}
