struct Cell { alive: Bool, age: Int }

impl Cell {
    fn tick(self) {
        if self.alive { self.age += 1 }
    }
}

struct Counter { n: Int }
impl Counter {
    fn bump(self) -> Int {
        self.n += 1
        return self.n
    }
}

fn mutate_copy(c) {
    c.n = 100
    return c.n
}

fn sum(xs) {
    let t = 0
    for x in xs { t += x * 2 }
    return t
}

fn max3(a: i32, b: i32, c: i32) -> i32 {
    let m = a
    if b > m { m = b }
    if c > m { m = c }
    return m
}

fn main() {
    let cells = [Cell(alive: true, age: 0), Cell(alive: false, age: 0), Cell(alive: true, age: 5)]
    for i in range(0, len(cells)) {
        let c = cells[i]
        c.tick()
        c.tick()
        cells[i] = c
    }
    for c in cells { print("{c.alive} {c.age}") }
    let k = Counter(n: 0)
    k.bump()
    k.bump()
    print(mutate_copy(k))
    print(k.n)
    let k2 = k
    k2.bump()
    print("{k.n} {k2.n}")
    print(sum([1, 2, 3]))
    print(max3(3, 9, 4))
    let x = 7
    let y = -7
    print("{x / 2} {y / 2} {x % 3} {y % 3}")
    print(0.1 + 0.2)
    print(1.0 / 4.0)
    print(10.0 / 4.0)
    print("tab\there")
    print(len("héllo"))
    print(upper("héllo"))
    let t = true
    let f = false
    print(t && !f || f)
    print(2 + 3 * 4 - 6 / 2)
    print(-2 * -3)
}
