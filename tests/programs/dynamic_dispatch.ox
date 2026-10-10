trait Shape {
    fn area(self) -> Float
    fn name(self) -> String
}
struct Rect { w: Float, h: Float }
struct Circle { r: Float }
impl Shape for Rect {
    fn area(self) -> Float { return self.w * self.h }
    fn name(self) -> String { return "rect" }
}
impl Shape for Circle {
    fn area(self) -> Float { return 3.0 * self.r * self.r }
    fn name(self) -> String { return "circle" }
}
struct Counter { n: Int, step: Int }
impl Counter {
    fn tick(self) { self.n = self.n + self.step }
    fn value(self) -> Int { return self.n }
}

// `s` has no annotation, so its struct is only known at runtime.
fn describe(s) { print("{s.name()}: {s.area()}") }
fn total(shapes) {
    let t = 0.0
    for s in shapes { t = t + s.area() }
    return t
}
fn bump(c) {
    c.tick()
    return c.value()
}
fn main() {
    describe(Rect(w: 2.0, h: 3.0))
    describe(Circle(r: 1.0))
    print(total([Rect(w: 1.0, h: 1.0), Circle(r: 2.0)]))
    let a = Counter(n: 0, step: 5)
    print(bump(a))
    print(a.value())
    let cs = [Counter(n: 1, step: 1), Counter(n: 10, step: 10)]
    let sum = 0
    for k in cs { k.tick(); sum = sum + k.value() }
    print(sum)
}
