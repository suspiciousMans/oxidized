fn gcd(a: Int, b: Int) -> Int {
    while b != 0 {
        let t = b
        b = a % b
        a = t
    }
    return a
}
fn lcm(a: Int, b: Int) -> Int { return a / gcd(a, b) * b }
fn main() {
    print(gcd(48, 18))
    print(lcm(4, 6))
    let acc = 1
    for i in 1..11 { acc = lcm(acc, i) }
    print(acc)
}
