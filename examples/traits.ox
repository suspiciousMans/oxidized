// Traits — a contract a struct can implement, resolved by static dispatch.
// A trait declares bodyless method signatures; each `impl Trait for Struct`
// block must define every one of them with a matching signature.

trait Shape {
    fn area(self) -> Float
    fn name(self) -> String
}

trait Scalable {
    fn scaled(self, k: Float) -> Float
}

struct Rect {
    w: Float,
    h: Float
}

struct Circle {
    r: Float
}

impl Shape for Rect {
    fn area(self) -> Float {
        return self.w * self.h
    }
    fn name(self) -> String {
        return "rect"
    }
}

// A struct can implement several traits, and can mix trait methods with
// plain inherent ones in an `impl Rect { ... }` block.
impl Scalable for Rect {
    fn scaled(self, k: Float) -> Float {
        return self.w * self.h * k
    }
}

impl Rect {
    fn perimeter(self) -> Float {
        return 2.0 * (self.w + self.h)
    }
}

impl Shape for Circle {
    fn area(self) -> Float {
        return 3.14159 * self.r * self.r
    }
    fn name(self) -> String {
        return "circle"
    }
}

// Dispatch is static: a method call needs a receiver whose struct type the
// checker knows, so a trait name can't be used as a dynamic "any Shape"
// parameter type. `fn describe(s) { print(s.name()) }` is rejected for that
// reason — write one call per concrete type instead.

fn main() {
    let r = Rect(w: 3.0, h: 4.0)
    let c = Circle(r: 1.0)

    print(r.name())
    print(r.area())
    print(r.perimeter())
    print(r.scaled(2.0))

    print(c.name())
    print(c.area())
}
