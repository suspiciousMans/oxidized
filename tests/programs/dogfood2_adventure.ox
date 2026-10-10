enum Room { Cellar, Hall, Library, Vault, Outside }

struct Game { room: Room, inv: List, moves: Int, log: List }

fn describe(r) {
    return match r {
        Room::Cellar() => "a damp cellar",
        Room::Hall() => "a grand hall",
        Room::Library() => "a dusty library",
        Room::Vault() => "a steel vault",
        Room::Outside() => "the open air",
    }
}

impl Game {
    fn go(self, dir) {
        let next = match (self.room, dir) {
            (Room::Cellar(), "up") => Room::Hall(),
            (Room::Hall(), "down") => Room::Cellar(),
            (Room::Hall(), "east") => Room::Library(),
            (Room::Library(), "west") => Room::Hall(),
            (Room::Library(), "down") => if contains(self.inv, "key") { Room::Vault() } else { Room::Library() },
            (Room::Vault(), "up") => Room::Library(),
            (Room::Hall(), "out") => if contains(self.inv, "gold") { Room::Outside() } else { Room::Hall() },
            (r, _) => r,
        }
        self.moves += 1
        if next == self.room {
            self.log = push(self.log, "{dir}: blocked")
        } else {
            self.log = push(self.log, "{dir}: {describe(next)}")
        }
        self.room = next
        self.pickup()
    }
    fn pickup(self) {
        let item = match self.room {
            Room::Cellar() => "key",
            Room::Vault() => "gold",
            _ => "",
        }
        if item != "" && !contains(self.inv, item) {
            self.inv = push(self.inv, item)
            self.log = push(self.log, "picked up {item}")
        }
    }
}

fn main() {
    let g = Game(room: Room::Cellar(), inv: [], moves: 0, log: [])
    g.pickup()
    let script = ["west", "up", "out", "east", "down", "up", "west", "down", "up", "out"]
    for cmd in script {
        g.go(cmd)
        if g.room == Room::Outside() { break }
    }
    for l in g.log { print(l) }
    print("moves={g.moves} inv={g.inv}")
}
