fn main() {
    let text = "the cat and the hat and the bat"
    let counts = map_new()
    for w in split(text, " ") {
        if map_has(counts, w) { counts = map_set(counts, w, map_get(counts, w) + 1) }
        else { counts = map_set(counts, w, 1) }
    }
    for k in map_keys(counts) { print("{k}: {map_get(counts, k)}") }
}
