fn main() {
    let total = 0
    for i in 0..4 {
        let sq = i * i
        total = total + sq
        if sq > 3 { print("big {sq}") }
    }
    print(total)
    let s = "ab"
    let r = ""
    for i in 0..3 { r = r + s }
    print(r)
}
