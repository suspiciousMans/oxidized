fn repeat(s: String, n: Int) -> String {
    let out = ""
    for i in 0..n { out = out + s }
    return out
}
fn pad_left(s: String, width: Int) -> String {
    let out = s
    while len(out) < width { out = " " + out }
    return out
}
fn main() {
    print(repeat("ab", 3))
    print("[{pad_left("7", 3)}]")
    for i in 1..4 { print(pad_left("{i * i}", 4)) }
}
