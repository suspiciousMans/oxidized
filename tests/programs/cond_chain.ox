fn grade(score: Int) -> String {
    if score >= 90 { return "A" }
    else { if score >= 80 { return "B" }
    else { if score >= 70 { return "C" } } }
    return "F"
}
fn main() {
    let out = []
    for s in [95, 85, 75, 10] { out = push(out, grade(s)) }
    print(join(out, ""))
    let x = 5
    let kind = "small"
    if x > 3 && x < 10 || x == 100 { kind = "mid" }
    print(kind, !(x > 3))
}
