struct Item { name: String, qty: Int, price: Int, cat: String }

fn cmp_item(a, b) {
    if a.cat != b.cat {
        if a.cat < b.cat { return -1 }
        return 1
    }
    if a.price != b.price { return b.price - a.price }
    if a.name < b.name { return -1 }
    if a.name > b.name { return 1 }
    return 0
}

fn total_by_cat(items) {
    let m = map_new()
    for it in items {
        let cur = 0
        if map_has(m, it.cat) { cur = map_get(m, it.cat) }
        m = map_set(m, it.cat, cur + it.qty * it.price)
    }
    return m
}

fn main() {
    let items = [
        Item(name: "bolt", qty: 100, price: 2, cat: "hardware"),
        Item(name: "saw", qty: 3, price: 25, cat: "tools"),
        Item(name: "hammer", qty: 5, price: 25, cat: "tools"),
        Item(name: "nut", qty: 80, price: 2, cat: "hardware"),
        Item(name: "paint", qty: 7, price: 18, cat: "supplies"),
        Item(name: "drill", qty: 2, price: 90, cat: "tools"),
    ]
    let sorted_items = sort_by(items, cmp_item)
    for it in sorted_items {
        print("{it.cat}/{it.name}: {it.qty} x {it.price}")
    }
    let totals = total_by_cat(items)
    for k in sort(map_keys(totals)) {
        print("{k} = {map_get(totals, k)}")
    }
    let low = []
    for it in items { if it.qty < 5 { low = push(low, it.name) } }
    print(join(sort(low), ", "))
}
