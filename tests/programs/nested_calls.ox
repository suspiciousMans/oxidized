fn double(x: Int) -> Int { return x * 2 }
fn inc(x: Int) -> Int { return x + 1 }
fn pipeline(x: Int) -> Int { return double(inc(double(inc(x)))) }
fn apply_all(fs, x) {
    let v = x
    for f in fs { v = f(v) }
    return v
}
fn main() {
    print(pipeline(3))
    print(apply_all([fn(x) { return x + 1 }, fn(x) { return x * 3 }], 4))
}
