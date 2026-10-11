struct Task { pri: Int, name: String }

impl Task {
    fn __lt__(self, other: Task) -> Bool {
        if self.pri != other.pri { return self.pri < other.pri }
        return self.name < other.name
    }
}

struct Heap { items: List }

impl Heap {
    fn push_item(self, t) {
        self.items = push(self.items, t)
        let i = len(self.items) - 1
        while i > 0 {
            let p = (i - 1) / 2
            if self.items[i] < self.items[p] {
                let tmp = self.items[i]
                self.items[i] = self.items[p]
                self.items[p] = tmp
                i = p
            } else {
                break
            }
        }
    }
    fn pop_item(self) {
        let top = self.items[0]
        let last = self.items[len(self.items) - 1]
        self.items = slice(self.items, 0, len(self.items) - 1)
        let n = len(self.items)
        if n > 0 {
            self.items[0] = last
            let i = 0
            while true {
                let l = 2 * i + 1
                let r = l + 1
                let m = i
                if l < n && self.items[l] < self.items[m] { m = l }
                if r < n && self.items[r] < self.items[m] { m = r }
                if m == i { break }
                let tmp = self.items[i]
                self.items[i] = self.items[m]
                self.items[m] = tmp
                i = m
            }
        }
        return top
    }
}

fn main() {
    let h = Heap(items: [])
    let data = [(5, "write"), (1, "boot"), (3, "read"), (1, "alpha"), (9, "halt"), (3, "parse")]
    for d in data {
        let (p, n) = d
        h.push_item(Task(pri: p, name: n))
    }
    while len(h.items) > 0 {
        let t = h.pop_item()
        print("{t.pri}:{t.name}")
    }
}
