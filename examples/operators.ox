// Operator overloading — a struct that defines `__add__`, `__sub__`,
// `__mul__`, `__div__`, or `__neg__` can be used with the matching
// arithmetic operator. Dispatch is on the *left* operand and is entirely
// static: `a + b` compiles to the same call as `a.__add__(b)`.
//
// Only the arithmetic operators are overloadable — `==`, `<`, `&&` and
// friends keep their built-in meaning for every value.

struct Vec2 {
    x: Int,
    y: Int
}

impl Vec2 {
    fn __add__(self, other: Vec2) -> Vec2 {
        return Vec2(x: self.x + other.x, y: self.y + other.y)
    }

    fn __sub__(self, other: Vec2) -> Vec2 {
        return Vec2(x: self.x - other.x, y: self.y - other.y)
    }

    // The right-hand operand doesn't have to be the same type: here it's a
    // scalar, so `v * 3` scales the vector.
    fn __mul__(self, k: Int) -> Vec2 {
        return Vec2(x: self.x * k, y: self.y * k)
    }

    fn __div__(self, k: Int) -> Vec2 {
        return Vec2(x: self.x / k, y: self.y / k)
    }

    fn __neg__(self) -> Vec2 {
        return Vec2(x: 0 - self.x, y: 0 - self.y)
    }

    fn show(self) -> String {
        return "(" + self.x as String + ", " + self.y as String + ")"
    }
}

// An operator method can arrive through a trait impl just as well — what
// matters is that the struct has the method.
trait Addable {
    fn __add__(self, other: Money) -> Money
}

struct Money {
    cents: Int
}

impl Addable for Money {
    fn __add__(self, other: Money) -> Money {
        return Money(cents: self.cents + other.cents)
    }
}

fn main() {
    let a = Vec2(x: 1, y: 2)
    let b = Vec2(x: 10, y: 20)

    print((a + b).show())
    print((b - a).show())
    print((a * 3).show())
    print((b / 2).show())
    print((-a).show())

    // Chains work: the inner `+` is known to produce a `Vec2`, so the
    // outer one dispatches on it too.
    print((a + b + a).show())

    let total = Money(cents: 150) + Money(cents: 275)
    print(total.cents)
}
