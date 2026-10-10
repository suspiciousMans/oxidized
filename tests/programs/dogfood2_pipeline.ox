fn compose(f, g) {
    return fn(x) { return g(f(x)) }
}

fn map_list(xs, f) {
    let out = []
    for x in xs { out = push(out, f(x)) }
    return out
}

fn filter_list(xs, p) {
    let out = []
    for x in xs { if p(x) { out = push(out, x) } }
    return out
}

fn fold(xs, init, f) {
    let acc = init
    for x in xs { acc = f(acc, x) }
    return acc
}

fn make_counter(step) {
    let n = 0
    return fn() {
        n += step
        return n
    }
}

fn curry_add(a) { return fn(b) { return fn(c) { return a + b + c } } }

fn main() {
    let inc = fn(x) { return x + 1 }
    let dbl = fn(x) { return x * 2 }
    let both = compose(inc, dbl)
    print(both(5))
    let rev = compose(dbl, inc)
    print(rev(5))
    let xs = range(1, 11)
    let evens = filter_list(xs, fn(x) { return x % 2 == 0 })
    print(evens)
    print(map_list(evens, fn(x) { return x * x }))
    print(fold(xs, 0, fn(a, b) { return a + b }))
    print(fold(map_list(xs, dbl), 1, fn(a, b) { return max(a, b) }))
    let c = make_counter(3)
    c()
    c()
    print(c())
    let words = ["apple", "fig", "banana", "kiwi"]
    print(map_list(words, fn(w) { return len(w) }))
    print(fold(words, "", fn(a, w) { return a + w[0] }))
    let c1 = curry_add(1)
    let c2 = c1(2)
    print(c2(3))
    let fs = [inc, dbl, both]
    print(map_list(fs, fn(f) { return f(10) }))
}
