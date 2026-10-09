fn mean(xs) -> Float {
    let s = 0.0
    for x in xs { s = s + x }
    return s / len(xs)
}
fn main() {
    print(mean([1.0, 2.0, 3.0, 4.0]))
    let xs = [2.5, 3.5]
    print(mean(xs) * 2.0, len(xs))
}
