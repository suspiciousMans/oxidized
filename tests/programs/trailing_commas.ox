struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Dot(Int,),
    Line(Int, Int,),
    Empty,
}

fn area(
    shape,
    scale,
) {
    return match shape {
        Shape::Dot(r,) => r * scale,
        Shape::Line(a, b,) => a * b * scale,
        Shape::Empty() => 0,
    }
}

fn main() {
    let p = Point(
        x: 3,
        y: 4,
    )
    let shapes = [
        Shape::Dot(2,),
        Shape::Line(3, 5,),
        Shape::Empty(),
    ]
    let total = 0
    for s in shapes {
        total += area(
            s,
            10,
        )
    }
    print(p.x + p.y)
    print(total)
    let add = fn(a, b,) { return a + b }
    print(add(1, 2,))
}
