fn inc(x) {
    return x + 1
}

fn double(x) {
    return x * 2
}

fn apply(f, x) {
    return f(x)
}

fn main() {
    let g = inc
    print(g(5))
    print(apply(inc, 10))
    print(apply(double, 10))
}
