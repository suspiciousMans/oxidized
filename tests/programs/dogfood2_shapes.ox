trait Shape {
    fn area(self) -> Float
    fn name(self) -> String { return "shape" }
    fn describe(self) -> String {
        return self.name() + " with area " + str(self.area())
    }
}

struct Rect { w: Float, h: Float }
struct Circle { r: Float }
struct Square { s: Float }

impl Shape for Rect {
    fn area(self) -> Float { return self.w * self.h }
    fn name(self) -> String { return "rect" }
}
impl Shape for Circle {
    fn area(self) -> Float { return 3.0 * self.r * self.r }
}
impl Shape for Square {
    fn area(self) -> Float { return self.s * self.s }
    fn name(self) -> String { return "square" }
}

fn largest<T: Shape>(a: T, b: T) -> String {
    if a.area() >= b.area() { return a.describe() }
    return b.describe()
}

fn total_area(shapes) {
    let t = 0.0
    for s in shapes { t += s.area() }
    return t
}

fn main() {
    let shapes = [Rect(w: 2.0, h: 3.5), Circle(r: 2.0), Square(s: 1.5)]
    for s in shapes { print(s.describe()) }
    print(total_area(shapes))
    print(largest(Rect(w: 1.0, h: 1.0), Rect(w: 2.0, h: 0.5)))
    print(largest(Square(s: 4.0), Square(s: 3.0)))
}
