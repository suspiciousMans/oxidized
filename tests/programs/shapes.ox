
trait Shape {
    fn area(self) -> Float
    fn label(self) -> String
}
struct Rect { w: Float, h: Float }
struct Circle { r: Float }
impl Shape for Rect {
    fn area(self) -> Float { return self.w * self.h }
    fn label(self) -> String { return "rect {self.w}x{self.h}" }
}
impl Shape for Circle {
    fn area(self) -> Float { return 3.0 * self.r * self.r }
    fn label(self) -> String { return "circle r={self.r}" }
}
fn main() {
    let r = Rect(w: 2.0, h: 3.5)
    let c = Circle(r: 2.0)
    print("{r.label()} -> {r.area()}")
    print("{c.label()} -> {c.area()}")
}
