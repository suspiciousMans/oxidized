
fn bubble(xs) {
    let n = len(xs)
    let i = 0
    while i < n {
        let j = 0
        while j < n - i - 1 {
            if xs[j] > xs[j + 1] {
                let tmp = xs[j]
                xs = set_at(xs, j, xs[j + 1])
                xs = set_at(xs, j + 1, tmp)
            }
            j = j + 1
        }
        i = i + 1
    }
    return xs
}
fn set_at(xs, i, v) {
    let out = []
    let k = 0
    for x in xs {
        if k == i { out = push(out, v) } else { out = push(out, x) }
        k = k + 1
    }
    return out
}
fn main() { print(bubble([5, 2, 9, 1, 5, 6, 0, 3])) }
