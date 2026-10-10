trait Shape {
    fn area(self) -> Int
}
struct Rect { w: Int, h: Int }
struct Square { s: Int }
impl Shape for Rect {
    fn area(self) -> Int { return self.w * self.h }
}
impl Shape for Square {
    fn area(self) -> Int { return self.s * self.s }
}
struct Slot<T: Shape> { item: T, label: String }
struct Cell<T> { v: T }
impl Cell<T> {
    fn get(self) -> T { return self.v }
    fn swap_in(self, other: T) -> T { return other }
    fn tag<U>(self, u: U) -> U { return u }
}
struct Ledger { total: Int }
impl Ledger {
    fn add<S: Shape>(self, x: S) -> Int { return self.total + x.area() }
}
fn main() {
    let a = Slot(item: Rect(w: 3, h: 4), label: "rect")
    let b = Slot(item: Square(s: 5), label: "sq")
    print(a.label + " " + str(a.item.area()))
    print(b.label + " " + str(b.item.area()))
    let c = Cell(v: 7)
    print(c.get() + c.swap_in(8))
    print(c.tag("done"))
    let l = Ledger(total: 100)
    print(l.add(Rect(w: 2, h: 5)))
    print(l.add(Square(s: 6)))
}
