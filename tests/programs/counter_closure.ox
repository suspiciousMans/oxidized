fn main() {
    let total = 0
    let adders = []
    for i in 1..4 {
        adders = push(adders, fn(x) { return x + i })
    }
    for f in adders { total = total + f(10) }
    print(total)
    let c = 0
    let inc = fn() { c = c + 1; return c }
    print(inc(), inc(), inc())
}
