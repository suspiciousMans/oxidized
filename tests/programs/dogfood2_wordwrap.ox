fn wrap(text, width) {
    let lines = []
    let cur = ""
    for w in split(text, " ") {
        if w == "" { continue }
        if cur == "" {
            cur = w
        } else if len(cur) + 1 + len(w) <= width {
            cur = cur + " " + w
        } else {
            lines = push(lines, cur)
            cur = w
        }
    }
    if cur != "" { lines = push(lines, cur) }
    return lines
}

fn pad_right(s, n) {
    let out = s
    while len(out) < n { out += " " }
    return out
}

fn center(s, n) {
    let total = n - len(s)
    let left = total / 2
    let out = ""
    for i in range(0, left) { out += " " }
    out += s
    while len(out) < n { out += " " }
    return out
}

fn count_vowels(s) {
    let n = 0
    for c in chars(lower(s)) {
        if contains("aeiou", c) { n += 1 }
    }
    return n
}

fn main() {
    let text = "the quick brown fox jumps over the lazy dog and keeps running far away"
    let lines = wrap(text, 20)
    for l in lines { print("|{pad_right(l, 20)}|") }
    for l in lines { print("|{center(l, 22)}|") }
    print(count_vowels(text))
    print(len(lines))
    let longest = ""
    for w in split(text, " ") { if len(w) > len(longest) { longest = w } }
    print(longest)
    print(replace(text, "the", "THE"))
    print(index_of(text, "fox"))
    print(starts_with(text, "the") && ends_with(text, "away"))
}
