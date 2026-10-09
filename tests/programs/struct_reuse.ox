struct P { x: Int, y: Int }
fn norm1(p: P) -> Int { return abs(p.x) + abs(p.y) }
fn shift(p: P, d: Int) -> P { return P(x: p.x + d, y: p.y + d) }
fn main() {
    let p = P(x: 3, y: -4)
    print(norm1(p))
    let q = shift(p, 2)
    print(norm1(q))
    print(norm1(p) + norm1(q))
    let ps = [p, q, shift(q, 1)]
    let total = 0
    for s in ps { total = total + norm1(s) }
    print(total)
}
