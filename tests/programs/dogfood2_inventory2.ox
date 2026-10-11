enum Kind { Weapon, Potion, Junk }

struct Item { name: String, kind: Kind, weight: Int, value: Int }

impl Item {
    fn ratio(self) -> Int { return self.value * 100 / self.weight }
    fn label(self) -> String {
        let k = match self.kind {
            Kind::Weapon() => "W",
            Kind::Potion() => "P",
            Kind::Junk() => "J",
        }
        return "[{k}] {self.name}"
    }
}

fn knapsack(items, cap) {
    let best = []
    for i in range(0, cap + 1) { best = push(best, 0) }
    for it in items {
        let w = cap
        while w >= it.weight {
            let cand = best[w - it.weight] + it.value
            if cand > best[w] { best[w] = cand }
            w -= 1
        }
    }
    return best[cap]
}

fn by_ratio(a, b) {
    if a.ratio() != b.ratio() { return b.ratio() - a.ratio() }
    if a.name < b.name { return -1 }
    return 1
}

fn main() {
    let items = [
        Item(name: "sword", kind: Kind::Weapon(), weight: 8, value: 40),
        Item(name: "elixir", kind: Kind::Potion(), weight: 2, value: 18),
        Item(name: "rock", kind: Kind::Junk(), weight: 5, value: 1),
        Item(name: "bow", kind: Kind::Weapon(), weight: 5, value: 25),
        Item(name: "herb", kind: Kind::Potion(), weight: 1, value: 4),
        Item(name: "axe", kind: Kind::Weapon(), weight: 6, value: 30),
    ]
    for it in sort_by(items, by_ratio) {
        print("{it.label()} ratio={it.ratio()}")
    }
    for cap in [0, 5, 10, 15, 22] { print("cap {cap}: {knapsack(items, cap)}") }
    let w = 0
    for it in items { if it.kind == Kind::Weapon() { w += it.weight } }
    print("weapon weight {w}")
}
