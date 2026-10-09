
fn make_counter() {
    let n = 0
    return fn() { n = n + 1; return n }
}
fn apply_n(f, k) {
    let out = []
    for i in 0..k { out = push(out, f(i)) }
    return out
}
fn main() {
    let c = make_counter()
    print(c())
    print(c())
    print(apply_n(fn(x) { return x * x }, 5))
}
