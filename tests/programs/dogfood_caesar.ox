fn shift_char(c, k) {
    let code = ord(c)
    if code >= 97 && code <= 122 {
        return chr((code - 97 + k) % 26 + 97)
    }
    if code >= 65 && code <= 90 {
        return chr((code - 65 + k) % 26 + 65)
    }
    return c
}

fn encrypt(s, k) {
    let out = ""
    for c in chars(s) {
        out += shift_char(c, k)
    }
    return out
}

fn is_palindrome(s) {
    let cleaned = ""
    for c in chars(lower(s)) {
        if contains("abcdefghijklmnopqrstuvwxyz", c) {
            cleaned += c
        }
    }
    return cleaned == reverse(cleaned)
}

fn main() {
    let msg = "Hello, World!"
    let enc = encrypt(msg, 3)
    print(enc)
    print(encrypt(enc, 23))
    print(is_palindrome("A man, a plan, a canal: Panama"))
    print(is_palindrome("hello"))
}
