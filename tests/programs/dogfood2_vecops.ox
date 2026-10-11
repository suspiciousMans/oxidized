struct V2 { x: Float, y: Float }

impl V2 {
    fn __add__(self, o: V2) -> V2 { return V2(x: self.x + o.x, y: self.y + o.y) }
    fn __sub__(self, o: V2) -> V2 { return V2(x: self.x - o.x, y: self.y - o.y) }
    fn __mul__(self, k: Float) -> V2 { return V2(x: self.x * k, y: self.y * k) }
    fn __neg__(self) -> V2 { return V2(x: -self.x, y: -self.y) }
    fn __eq__(self, o: V2) -> Bool { return self.x == o.x && self.y == o.y }
    fn dot(self, o: V2) -> Float { return self.x * o.x + self.y * o.y }
    fn len2(self) -> Float { return self.dot(self) }
}

fn centroid(ps) {
    let acc = V2(x: 0.0, y: 0.0)
    for p in ps { acc = acc + p }
    return acc * (1.0 / len(ps))
}

fn main() {
    let a = V2(x: 1.0, y: 2.0)
    let b = V2(x: 3.0, y: -1.0)
    print(a + b)
    print(a - b)
    print(a * 2.5)
    print(-a)
    print(a.dot(b))
    print(a == V2(x: 1.0, y: 2.0))
    print(a != b)
    print((a + b) * 0.5)
    print(centroid([a, b, V2(x: 5.0, y: 5.0)]).len2())
}
