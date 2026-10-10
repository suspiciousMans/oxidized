fn count_words(text) {
    let freq = map_new()
    for w in split(lower(text), " ") {
        let word = trim(replace(replace(w, ",", ""), ".", ""))
        if len(word) == 0 {
            continue
        }
        if map_has(freq, word) {
            freq = map_set(freq, word, map_get(freq, word) + 1)
        } else {
            freq = map_set(freq, word, 1)
        }
    }
    return freq
}

fn main() {
    let text = "the quick brown fox jumps over the lazy dog. The dog barks, the fox runs."
    let freq = count_words(text)
    let keys = map_keys(freq)
    let sorted_keys = sort(keys)
    for k in sorted_keys {
        print("{k}: {map_get(freq, k)}")
    }
    let best = ""
    let best_n = 0
    for k in keys {
        if map_get(freq, k) > best_n {
            best = k
            best_n = map_get(freq, k)
        }
    }
    print("most common: {best} ({best_n})")
}
