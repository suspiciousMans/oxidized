struct Seg { a: (Int, Int), b: (Int, Int) }
fn len2(s: Seg) -> Int {
    let (x1, y1) = s.a
    let (x2, y2) = s.b
    return abs(x2 - x1) + abs(y2 - y1)
}
fn main() {
    let s = Seg(a: (0, 0), b: (3, -4))
    print(len2(s))
    let segs = [s, Seg(a: (1, 1), b: (2, 2))]
    let t = 0
    for g in segs { t = t + len2(g) }
    print(t)
}
