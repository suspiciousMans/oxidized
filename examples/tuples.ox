// Tuples — fixed-size groups of values of any types.
//
//   (1, "a", true)        a tuple literal           (7,) is a 1-tuple
//   t.0   or   t[0]       positional access
//   let (a, b) = t        destructuring (nests, and `_` skips an element)
//   match t { (0, y) => ..., (x, y) => ... }
//   (Int, String)         tuple type, in params / returns / lets

fn divmod(a: Int, b: Int) -> (Int, Int) {
    return (a / b, a % b)
}

fn swap(p: (Int, Int)) -> (Int, Int) {
    let (a, b) = p
    return (b, a)
}

fn classify(p: (Int, Int)) -> String {
    return match p {
        (0, 0) => "origin",
        (0, y) => "on the y axis at {y}",
        (x, 0) => "on the x axis at {x}",
        (x, y) => "at {x},{y}"
    }
}

fn main() {
    let (q, r) = divmod(17, 5)
    print("17 / 5 = {q} remainder {r}")
    print(swap((1, 2)))

    let t = ("bob", 41, true)
    print(t)
    print("{t.0} is {t.1}")

    let ((a, b), c) = ((1, 2), 3)
    print(a + b + c)

    print(classify((0, 0)))
    print(classify((0, 7)))
    print(classify((4, 0)))
    print(classify((2, 3)))
}
