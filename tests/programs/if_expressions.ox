enum Shape {
    Circle(Int),
    Rect(Int, Int),
}

fn classify(n) {
    return if n < 0 {
        "negative"
    } else if n == 0 {
        "zero"
    } else if n < 10 {
        "small"
    } else {
        "large"
    }
}

fn area(s) {
    return match s {
        Shape::Circle(r) => if r > 100 { 0 } else { 3 * r * r },
        Shape::Rect(w, h) => {
            let a = w * h
            if a > 50 {
                50
            } else {
                a
            }
        },
    }
}

fn abs_diff(a, b) {
    return if a > b { a - b } else { b - a }
}

fn main() {
    for n in [-5, 0, 7, 12] {
        print("{n}: {classify(n)}")
    }
    print(area(Shape::Circle(2)))
    print(area(Shape::Circle(500)))
    print(area(Shape::Rect(3, 4)))
    print(area(Shape::Rect(10, 10)))
    print(abs_diff(3, 10) + abs_diff(10, 3))

    let x = 7
    let label = if x % 2 == 0 { "even" } else { "odd" }
    print(label)
    let nested = if x > 0 { if x > 5 { "big" } else { "pos" } } else { "neg" }
    print(nested)
    print(max(if x > 3 { x } else { 3 }, 4) * 2)

    let total = 0
    let e = Shape::Rect(1, 2)
    match e {
        Shape::Circle(r) => { total += r },
        Shape::Rect(w, h) => {
            if w > h {
                total += w
            } else {
                total += h
            }
        },
    }
    print(total)
}
