struct Counter { n: Int, step: Int }
impl Counter {
    fn tick(self) { self.n = self.n + self.step }
    fn value(self) -> Int { return self.n }
}
fn main() {
    let c = Counter(n: 0, step: 3)
    for i in 0..5 { c.tick() }
    print(c.value())
    let d = Counter(n: 1, step: 1)
    let e = Counter(n: 10, step: 10)
    d.tick()
    e.tick()
    print(d.value() + e.value())
}
