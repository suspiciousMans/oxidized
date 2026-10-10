// Trait bounds on generic functions: `T: Shape` means a call must pass a struct
// that implements Shape, and the body may use only what Shape declares.

trait Shape {
    fn area(self) -> Float
    fn name(self) -> String { return "shape" }
}

trait Scalable {
    fn scale(self, k: Float) -> Float
}

struct Rect { w: Float, h: Float }
struct Circle { r: Float }

impl Shape for Rect {
    fn area(self) -> Float { return self.w * self.h }
    fn name(self) -> String { return "rect" }
}
impl Scalable for Rect {
    fn scale(self, k: Float) -> Float { return self.w * self.h * k }
}
impl Shape for Circle {
    fn area(self) -> Float { return 3.0 * self.r * self.r }
}

fn describe<T: Shape>(s: T) -> String {
    return s.name() + ": " + str(s.area())
}

fn bigger<T: Shape>(a: T, b: T) -> Bool {
    return a.area() > b.area()
}

// Several bounds, and a bounded value passed on to another bounded function.
fn report<T: Shape + Scalable>(s: T) -> String {
    return describe(s) + " (x2: " + str(s.scale(2.0)) + ")"
}

fn main() {
    let r = Rect(w: 3.0, h: 4.0)
    let c = Circle(r: 2.0)
    print(describe(r))
    print(describe(c))
    print(bigger(r, r))
    print(report(r))
}
