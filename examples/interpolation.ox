// String interpolation — `{expr}` inside a string literal is replaced by the
// value of the expression, converted to a String the way `as String` would.
// Write `{{` and `}}` for literal braces; an empty `{}` is left as written.

struct Point {
    x: Int,
    y: Int
}

fn describe(p: Point) -> String {
    return "({p.x}, {p.y}) is {p.x + p.y} away from the origin's axes"
}

fn main() {
    let name = "world"
    let n = 3
    print("hello {name}!")
    print("{n} + 1 = {n + 1}")
    print("braces: {{not interpolated}} and {} stay")
    print(describe(Point(x: 3, y: 4)))
    let items = [10, 20, 30]
    print("first={items[0]} count={len(items)} big={items[2] > 25}")
}
