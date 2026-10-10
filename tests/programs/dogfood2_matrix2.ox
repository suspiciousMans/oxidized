fn zeros(n: Int, m: Int) {
    let rows = []
    for i in range(0, n) {
        let r = []
        for j in range(0, m) { r = push(r, 0) }
        rows = push(rows, r)
    }
    return rows
}

fn matmul(a, b) {
    let n = len(a)
    let m = len(b[0])
    let k = len(b)
    let c = zeros(n, m)
    for i in range(0, n) {
        for j in range(0, m) {
            let s = 0
            for t in range(0, k) { s += a[i][t] * b[t][j] }
            c[i][j] = s
        }
    }
    return c
}

fn transpose(a) {
    let t = zeros(len(a[0]), len(a))
    for i in range(0, len(a)) {
        for j in range(0, len(a[0])) { t[j][i] = a[i][j] }
    }
    return t
}

fn identity(n) {
    let m = zeros(n, n)
    for i in range(0, n) { m[i][i] = 1 }
    return m
}

fn mpow(a, e) {
    let result = identity(len(a))
    let base = a
    while e > 0 {
        if e % 2 == 1 { result = matmul(result, base) }
        base = matmul(base, base)
        e = e / 2
    }
    return result
}

fn show(m) {
    for row in m { print(join(row, " ")) }
}

fn trace(m) {
    let t = 0
    for i in range(0, len(m)) { t += m[i][i] }
    return t
}

fn main() {
    let a = [[1, 2, 3], [4, 5, 6]]
    show(transpose(a))
    show(matmul(a, transpose(a)))
    let fibm = [[1, 1], [1, 0]]
    show(mpow(fibm, 30))
    print(trace(mpow([[2, 1, 0], [0, 2, 1], [1, 0, 2]], 5)))
    let b = zeros(2, 2)
    let c = b
    c[0][0] = 9
    print(b[0][0])
}
