fn fact(n: Int) -> Int { if n <= 1 { return 1 } return n * fact(n - 1) }
fn sum_list(xs) { if len(xs) == 0 { return 0 } return xs[0] + sum_list(slice(xs, 1, len(xs))) }
fn hanoi(n: Int, from: String, to: String, via: String) -> Int {
    if n == 0 { return 0 }
    return hanoi(n - 1, from, via, to) + 1 + hanoi(n - 1, via, to, from)
}
fn main() {
    print(fact(10))
    print(sum_list([1, 2, 3, 4, 5]))
    print(hanoi(5, "a", "c", "b"))
}
