// Comparison overloading: __eq__ decides == and !=, __lt__ decides < > <= >=.

struct Version {
    major: Int,
    minor: Int,
    label: String
}

impl Version {
    // The label is cosmetic: two versions are equal when the numbers are.
    fn __eq__(self, other: Version) -> Bool {
        return self.major == other.major && self.minor == other.minor
    }
    fn __lt__(self, other: Version) -> Bool {
        if self.major != other.major { return self.major < other.major }
        return self.minor < other.minor
    }
}

struct Plain {
    n: Int
}

fn newest(vs) {
    let best = vs[0]
    for v in vs {
        if best < v { best = v }
    }
    return best
}

fn main() {
    let a = Version(major: 1, minor: 2, label: "alpha")
    let b = Version(major: 1, minor: 10, label: "beta")
    let c = Version(major: 1, minor: 2, label: "gamma")

    print(a == c)
    print(a != c)
    print(a == b)
    print(a < b)
    print(a > b)
    print(a <= c)
    print(a >= c)
    print(b >= a)

    // Receivers whose struct isn't known statically take the same path.
    let vs = [b, a, c]
    print(vs[0] == vs[1])
    print(vs[1] == vs[2])
    print(vs[0] > vs[1])
    print(newest(vs).minor)

    // sort() and contains() follow the overloads too.
    let sorted = sort(vs)
    for v in sorted { print(v.label) }
    print(contains(vs, Version(major: 1, minor: 10, label: "other")))

    // A struct without them still compares field by field.
    print(Plain(n: 1) == Plain(n: 1))
    print(Plain(n: 1) < Plain(n: 2))

    // Int and Float compare by value.
    print(1 < 0.5)
    print(0.5 < 1)
    print(2 >= 2.0)
}
