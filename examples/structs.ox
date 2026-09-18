struct Point {
    x: Int,
    y: Int
}

fn dist_sq(p: Point) -> Int {
    return p.x * p.x + p.y * p.y
}

fn main() {
    let p = Point(x: 3, y: 4)
    print(p.x)
    print(p.y)
    print(dist_sq(p))
}
