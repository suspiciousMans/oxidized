fn steps(n: Int) -> Int {
    let c = 0
    while n != 1 {
        if n % 2 == 0 { n = n / 2 } else { n = 3 * n + 1 }
        c = c + 1
    }
    return c
}
fn main() {
    let best = 0
    let best_n = 0
    for n in 1..30 {
        let s = steps(n)
        if s > best { best = s; best_n = n }
    }
    print("longest under 30: {best_n} with {best} steps")
}
