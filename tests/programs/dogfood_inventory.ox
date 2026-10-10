struct Item {
    name: String,
    qty: Int,
    price: Float,
}

struct Inventory {
    items: List,
    log: List,
}

impl Inventory {
    fn add(self, name, qty, price) {
        let i = self.find(name)
        if i >= 0 {
            self.items[i].qty += qty
        } else {
            self.items = push(self.items, Item(name: name, qty: qty, price: price))
        }
        self.log = push(self.log, "add {name} x{qty}")
    }

    fn find(self, name) {
        let i = 0
        while i < len(self.items) {
            if self.items[i].name == name {
                return i
            }
            i += 1
        }
        return -1
    }

    fn remove(self, name, qty) {
        let i = self.find(name)
        if i < 0 {
            return Result::Err("no such item: {name}")
        }
        if self.items[i].qty < qty {
            return Result::Err("not enough {name}: have {self.items[i].qty}, need {qty}")
        }
        self.items[i].qty -= qty
        self.log = push(self.log, "remove {name} x{qty}")
        return Result::Ok(self.items[i].qty)
    }

    fn total_value(self) {
        let total = 0.0
        for it in self.items {
            total += it.price * (it.qty as Float)
        }
        return total
    }
}

fn describe(r) {
    return match r {
        Result::Ok(left) => "ok, {left} left",
        Result::Err(msg) => "error: {msg}",
    }
}

fn main() {
    let inv = Inventory(items: [], log: [])
    inv.add("widget", 10, 2.5)
    inv.add("gadget", 3, 10.0)
    inv.add("widget", 5, 2.5)
    print(describe(inv.remove("widget", 4)))
    print(describe(inv.remove("gadget", 5)))
    print(describe(inv.remove("doohickey", 1)))
    print(inv.total_value())
    for line in inv.log {
        print(line)
    }
    let names = []
    for it in inv.items {
        names = push(names, upper(it.name))
    }
    print(join(names, ", "))
}
