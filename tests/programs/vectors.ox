
struct V { x: Int, y: Int }
impl V {
    fn __add__(self, o: V) -> V { return V(x: self.x + o.x, y: self.y + o.y) }
    fn __mul__(self, k: Int) -> V { return V(x: self.x * k, y: self.y * k) }
    fn __neg__(self) -> V { return V(x: 0 - self.x, y: 0 - self.y) }
    fn dot(self, o: V) -> Int { return self.x * o.x + self.y * o.y }
}
fn main() {
    let a = V(x: 1, y: 2)
    let b = V(x: 3, y: 4)
    let c = a + b * 2 + -a
    print("{c.x},{c.y} dot={a.dot(b)}")
    let (p, q) = (c.x, c.y)
    print(p * q)
}
