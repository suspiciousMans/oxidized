fn sieve(n) {
    let is_prime = []
    for i in range(0, n + 1) {
        is_prime = push(is_prime, true)
    }
    is_prime[0] = false
    is_prime[1] = false
    let i = 2
    while i * i <= n {
        if is_prime[i] {
            let j = i * i
            while j <= n {
                is_prime[j] = false
                j += i
            }
        }
        i += 1
    }
    let out = []
    for k in range(0, n + 1) {
        if is_prime[k] {
            out = push(out, k)
        }
    }
    return out
}

fn gcd(a, b) {
    while b != 0 {
        let t = b
        b = a % b
        a = t
    }
    return a
}

fn fib_memo(n, memo) {
    if n < 2 {
        return n
    }
    if map_has(memo, n) {
        return map_get(memo, n)
    }
    return fib_memo(n - 1, memo) + fib_memo(n - 2, memo)
}

fn main() {
    let ps = sieve(50)
    print(ps)
    print(len(sieve(10000)))
    print(gcd(48, 18))
    print(gcd(17, 5))
    print(fib_memo(20, map_new()))
    let total = 0
    for p in ps {
        total += p
    }
    print(total)
    print(sum(ps))
}
