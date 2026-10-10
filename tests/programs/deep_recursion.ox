fn depth(n) {
    if n == 0 {
        return 0
    }
    return 1 + depth(n - 1)
}

fn sum_to(n) {
    if n == 0 {
        return 0
    }
    return n + sum_to(n - 1)
}

fn main() {
    print(depth(50000))
    print(sum_to(100000))
}
