fn zeros(n, m) {
    let out = []
    for i in range(0, n) {
        let row = []
        for j in range(0, m) { row = push(row, 0.0) }
        out = push(out, row)
    }
    return out
}

fn matmul(a, b) {
    let n = len(a)
    let m = len(b[0])
    let k = len(b)
    let c = zeros(n, m)
    for i in range(0, n) {
        for j in range(0, m) {
            for t in range(0, k) {
                c[i][j] += a[i][t] * b[t][j]
            }
        }
    }
    return c
}

fn identity(n) {
    let m = zeros(n, n)
    for i in range(0, n) { m[i][i] = 1.0 }
    return m
}

fn mat_pow(a, p) {
    let result = identity(len(a))
    let base = a
    while p > 0 {
        if p % 2 == 1 { result = matmul(result, base) }
        base = matmul(base, base)
        p = p / 2
    }
    return result
}

fn main() {
    let fibm = [[1.0, 1.0], [1.0, 0.0]]
    let r = mat_pow(fibm, 30)
    print(r[0][1])
    print(matmul([[1.0, 2.0], [3.0, 4.0]], [[5.0, 6.0], [7.0, 8.0]]))
}
