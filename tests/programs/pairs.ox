fn minmax(xs) -> (Int, Int) {
    let lo = xs[0]
    let hi = xs[0]
    for x in xs {
        if x < lo { lo = x }
        if x > hi { hi = x }
    }
    return (lo, hi)
}
fn main() {
    let (lo, hi) = minmax([4, 9, 2, 7])
    print("range {lo}..{hi}")
    let pairs = []
    for i in 0..3 { pairs = push(pairs, (i, i * i)) }
    for p in pairs { let (a, b) = p; print("{a}^2={b}") }
}
