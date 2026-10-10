trait Shape {
    fn area(self) -> Float
    fn name(self) -> String { return "shape" }
    fn describe(self) -> String {
        return self.name() + " with area " + str(self.area())
    }
    fn hook(self) {}
}
struct Sq { s: Float }
struct Circ { r: Float }
impl Shape for Sq {
    fn area(self) -> Float { return self.s * self.s }
    fn name(self) -> String { return "square" }
}
impl Shape for Circ {
    fn area(self) -> Float { return 3.0 * self.r * self.r }
}
fn show(x) { print(x.describe()) x.hook() }
fn main() {
    let q = Sq(s: 2.0)
    let c = Circ(r: 1.0)
    print(q.describe())
    print(c.describe())
    show(c)
    let xs = [q, c]
    for x in xs { show(x) }
}
