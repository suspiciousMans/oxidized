fn is_palindrome(s) {
    let cs = []
    for c in chars(lower(s)) {
        if contains("abcdefghijklmnopqrstuvwxyz0123456789", c) { cs = push(cs, c) }
    }
    return cs == reverse(cs)
}

fn sorted_letters(s) {
    return join(sort(chars(lower(s))), "")
}

fn is_anagram(a, b) {
    return sorted_letters(a) == sorted_letters(b)
}

fn caesar(s, k) {
    let out = ""
    for c in chars(s) {
        let o = ord(c)
        if o >= 97 && o <= 122 {
            out += chr((o - 97 + k) % 26 + 97)
        } else if o >= 65 && o <= 90 {
            out += chr((o - 65 + k) % 26 + 65)
        } else {
            out += c
        }
    }
    return out
}

fn rle(s) {
    let out = ""
    let cs = chars(s)
    let i = 0
    while i < len(cs) {
        let j = i
        while j < len(cs) && cs[j] == cs[i] { j += 1 }
        out += "{j - i}{cs[i]}"
        i = j
    }
    return out
}

fn unrle(s) {
    let out = ""
    let n = 0
    for c in chars(s) {
        if contains("0123456789", c) {
            n = n * 10 + (c as Int)
        } else {
            for k in range(0, n) { out += c }
            n = 0
        }
    }
    return out
}

fn title(s) {
    let words = []
    for w in split(s, " ") {
        if len(w) > 0 { words = push(words, upper(w[0]) + slice(w, 1, len(w))) }
    }
    return join(words, " ")
}

fn main() {
    print(is_palindrome("A man, a plan, a canal: Panama"))
    print(is_palindrome("hello"))
    print(is_anagram("Listen", "Silent"))
    print(is_anagram("abc", "abd"))
    print(caesar("Hello, World!", 3))
    print(caesar(caesar("Hello, World!", 3), 23))
    print(rle("aaabccddddde"))
    print(unrle(rle("aaabccddddde")))
    print(rle("zzzzzzzzzzzz"))
    print(title("the quick  brown fox"))
}
