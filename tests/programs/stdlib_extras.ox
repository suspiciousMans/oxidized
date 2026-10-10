fn main() {
    let words = ["pear", "apple", "fig", "banana"]
    print(sort(words))
    print(sort_by(words, fn(a, b) { return len(a) - len(b) }))
    print(reverse(sort(words)))
    print(sort([3.5, 1, 2.25]))
    print(sum([1, 2, 3, 4]))
    print(sum([0.5, 0.25]))
    print(sum([]))

    let s = "héllo"
    print(chars(s))
    print(reverse(s))
    print(ord("A"))
    print(chr(97))
    print(index_of(words, "fig"))
    print(index_of(s, "l"))
    print(index_of(words, "kiwi"))

    print(bit_and(12, 10))
    print(bit_or(12, 10))
    print(bit_xor(12, 10))
    print(shl(1, 10))
    print(shr(1024, 3))

    let counts = map_new()
    for w in ["a", "b", "a", "c", "a", "b"] {
        if map_has(counts, w) {
            counts[w] += 1
        } else {
            counts[w] = 1
        }
    }
    for k in sort(map_keys(counts)) {
        print("{k} -> {counts[k]}")
    }
    counts["a"] = 100
    print(counts["a"] + counts["b"])
    let nested = map_new()
    nested["xs"] = [1, 2, 3]
    nested["xs"][1] = 20
    print(nested["xs"])
}
