fn hanoi(n, from, to, via, moves) {
    if n == 0 { return moves }
    moves = hanoi(n - 1, from, via, to, moves)
    moves = push(moves, "{from}->{to}")
    return hanoi(n - 1, via, to, from, moves)
}

fn permutations(xs) {
    if len(xs) <= 1 { return [xs] }
    let out = []
    for i in range(0, len(xs)) {
        let rest = []
        for j in range(0, len(xs)) {
            if j != i { rest = push(rest, xs[j]) }
        }
        for p in permutations(rest) {
            let q = [xs[i]]
            for e in p { q = push(q, e) }
            out = push(out, q)
        }
    }
    return out
}

fn queens(n, row, cols, count) {
    if row == n { return count + 1 }
    for c in range(0, n) {
        let ok = true
        for r in range(0, row) {
            let cc = cols[r]
            if cc == c || abs(cc - c) == row - r { ok = false }
        }
        if ok {
            count = queens(n, row + 1, push(cols, c), count)
        }
    }
    return count
}

fn main() {
    let m = hanoi(4, "A", "C", "B", [])
    print(len(m))
    print(join(slice(m, 0, 5), " "))
    let ps = permutations([1, 2, 3])
    print(len(ps))
    for p in ps { print(join(p, "")) }
    print(queens(6, 0, [], 0))
    print(queens(8, 0, [], 0))
}
