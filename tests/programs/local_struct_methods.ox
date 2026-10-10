fn main() {
    struct C { n: Int }
    impl C {
        fn tick(self) { self.n = self.n + 1 }
        fn get(self) -> Int { return self.n }
    }
    let c = C(n: 1)
    c.tick()
    c.tick()
    print(c.get())
    print(C(n: 5).get() + 1)
    let xs = [C(n: 7)]
    print(xs[0].get())
}
