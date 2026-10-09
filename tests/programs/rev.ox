fn reverse(s: String) -> String {
    let out = ""
    let i = len(s) - 1
    while i >= 0 {
        out = out + slice(s, i, i + 1)
        i = i - 1
    }
    return out
}
fn is_pal(s: String) -> Bool { return reverse(s) == s }
fn main() {
    print(reverse("hello"))
    print(is_pal("racecar"), is_pal("abc"))
}
