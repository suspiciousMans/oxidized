trait Scorable {
    fn score(self) -> Int
}

struct Player { name: String, pts: Int }
struct Team { name: String, members: List }

impl Scorable for Player {
    fn score(self) -> Int { return self.pts }
}

impl Scorable for Team {
    fn score(self) -> Int {
        let t = 0
        for m in self.members { t += m.score() }
        return t
    }
}

fn best<T: Scorable>(items: List) -> Int {
    let top = 0
    for it in items {
        if it.score() > top { top = it.score() }
    }
    return top
}

fn rank<T: Scorable>(a: T, b: T) -> Int {
    if a.score() > b.score() { return 1 }
    if a.score() < b.score() { return -1 }
    return 0
}

fn swap_pair<A, B>(p: (A, B)) -> (B, A) {
    let (x, y) = p
    return (y, x)
}

fn first_or<T>(xs: List, d: T) -> T {
    if len(xs) == 0 { return d }
    return xs[0]
}

fn main() {
    let a = Player(name: "a", pts: 10)
    let b = Player(name: "b", pts: 25)
    let c = Player(name: "c", pts: 7)
    let t1 = Team(name: "red", members: [a, b])
    let t2 = Team(name: "blue", members: [c])
    print(rank(a, b))
    print(rank(t1, t2))
    print(rank(c, c))
    print(best([a, b, c]))
    print(best([t1, t2]))
    print(swap_pair((1, "x")))
    print(first_or([], "none"))
    print(first_or([5, 6], 0))
}
