fn mat_mul(a, b, n: Int) {
    let out = []
    for i in 0..n {
        let row = []
        for j in 0..n {
            let s = 0
            for k in 0..n { s = s + a[i][k] * b[k][j] }
            row = push(row, s)
        }
        out = push(out, row)
    }
    return out
}
fn main() {
    let a = [[1, 2], [3, 4]]
    let b = [[5, 6], [7, 8]]
    print(mat_mul(a, b, 2))
}
