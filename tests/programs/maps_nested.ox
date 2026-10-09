fn main() {
    let inv = map_new()
    inv = map_set(inv, "apple", 3)
    inv = map_set(inv, "pear", 5)
    let total = 0
    for k in map_keys(inv) { total = total + map_get(inv, k) }
    print(total)
    inv = map_remove(inv, "apple")
    print(map_has(inv, "apple"), len(inv))
    print(unwrap_or(map_try_get(inv, "kiwi"), 0))
}
