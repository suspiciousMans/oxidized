fn make_adder(n: Int) { return fn(x) { return x + n } }
fn compose(f, g) { return fn(x) { return f(g(x)) } }
fn main() {
    let add2 = make_adder(2)
    let add5 = make_adder(5)
    let both = compose(add2, add5)
    print(both(10))
    let fs = [add2, add5]
    let total = 0
    for f in fs { total = total + f(1) }
    print(total)
}
