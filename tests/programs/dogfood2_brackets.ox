fn matching(c) {
    return match c {
        ")" => "(",
        "]" => "[",
        "}}" => "{{",
        _ => "",
    }
}

fn balanced(s) {
    let stack = []
    for c in chars(s) {
        if contains("([{{", c) {
            stack = push(stack, c)
        } else if matching(c) != "" {
            if len(stack) == 0 { return false }
            if stack[len(stack) - 1] != matching(c) { return false }
            stack = slice(stack, 0, len(stack) - 1)
        }
    }
    return len(stack) == 0
}

fn rpn(expr) {
    let st = []
    for tok in split(expr, " ") {
        if contains(["+", "-", "*", "/"], tok) {
            let b = st[len(st) - 1]
            let a = st[len(st) - 2]
            st = slice(st, 0, len(st) - 2)
            let r = match tok {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                _ => a / b,
            }
            st = push(st, r)
        } else {
            st = push(st, tok as Int)
        }
    }
    return st[0]
}

fn roman(n) {
    let vals = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1]
    let syms = ["M", "CM", "D", "CD", "C", "XC", "L", "XL", "X", "IX", "V", "IV", "I"]
    let out = ""
    for i in range(0, len(vals)) {
        while n >= vals[i] {
            out += syms[i]
            n -= vals[i]
        }
    }
    return out
}

fn to_base(n, b) {
    if n == 0 { return "0" }
    let digits = "0123456789abcdef"
    let out = ""
    while n > 0 {
        out = digits[n % b] + out
        n = n / b
    }
    return out
}

fn main() {
    for s in ["([]{{}})", "([)]", "((", "", "a(b)c]"] {
        print("'{s}' {balanced(s)}")
    }
    print(rpn("3 4 + 2 *"))
    print(rpn("5 1 2 + 4 * + 3 -"))
    for n in [4, 9, 14, 1994, 2024] { print("{n} {roman(n)}") }
    print(to_base(255, 2))
    print(to_base(255, 16))
    print(to_base(1000, 7))
}
