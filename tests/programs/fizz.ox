fn fizz(n: Int) -> String {
    if n % 15 == 0 { return "FizzBuzz" }
    if n % 3 == 0 { return "Fizz" }
    if n % 5 == 0 { return "Buzz" }
    return "{n}"
}
fn main() {
    let out = []
    for i in 1..16 { out = push(out, fizz(i)) }
    print(join(out, ","))
}
