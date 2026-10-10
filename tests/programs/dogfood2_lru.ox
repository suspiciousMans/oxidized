struct Lru { cap: Int, store: Map, order: List, hits: Int, misses: Int }

fn lru_new(cap) {
    return Lru(cap: cap, store: map_new(), order: [], hits: 0, misses: 0)
}

fn remove_key(xs, k) {
    let out = []
    for x in xs {
        if x != k { out = push(out, x) }
    }
    return out
}

impl Lru {
    fn get(self, k) {
        if map_has(self.store, k) {
            self.hits += 1
            self.order = push(remove_key(self.order, k), k)
            return map_get(self.store, k)
        }
        self.misses += 1
        return -1
    }
    fn put(self, k, v) {
        if map_has(self.store, k) {
            self.order = remove_key(self.order, k)
        } else if len(self.order) >= self.cap {
            let victim = self.order[0]
            self.order = slice(self.order, 1, len(self.order))
            self.store = map_remove(self.store, victim)
            print("evict {victim}")
        }
        self.store = map_set(self.store, k, v)
        self.order = push(self.order, k)
    }
}

fn main() {
    let c = lru_new(3)
    c.put("a", 1)
    c.put("b", 2)
    c.put("c", 3)
    print(c.get("a"))
    c.put("d", 4)
    print(c.get("b"))
    print(c.get("c"))
    c.put("e", 5)
    print(c.get("a"))
    print(c.order)
    print("hits={c.hits} misses={c.misses}")
}
