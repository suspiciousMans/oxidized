fn from_str(s) {
    let ds = []
    for c in reverse(chars(s)) { ds = push(ds, c as Int) }
    return ds
}

fn to_str(ds) {
    let out = ""
    let i = len(ds) - 1
    while i >= 0 {
        out += ds[i] as String
        i -= 1
    }
    return out
}

fn add(a, b) {
    let out = []
    let carry = 0
    let i = 0
    while i < len(a) || i < len(b) || carry > 0 {
        let s = carry
        if i < len(a) { s += a[i] }
        if i < len(b) { s += b[i] }
        out = push(out, s % 10)
        carry = s / 10
        i += 1
    }
    return out
}

fn mul(a, b) {
    let res = []
    for i in range(0, len(a) + len(b)) { res = push(res, 0) }
    for i in range(0, len(a)) {
        let carry = 0
        for j in range(0, len(b)) {
            let cur = res[i + j] + a[i] * b[j] + carry
            res[i + j] = cur % 10
            carry = cur / 10
        }
        let k = i + len(b)
        while carry > 0 {
            let cur = res[k] + carry
            res[k] = cur % 10
            carry = cur / 10
            k += 1
        }
    }
    while len(res) > 1 && res[len(res) - 1] == 0 {
        res = slice(res, 0, len(res) - 1)
    }
    return res
}

fn factorial(n) {
    let acc = from_str("1")
    for k in range(2, n + 1) {
        acc = mul(acc, from_str(k as String))
    }
    return acc
}

fn main() {
    print(to_str(add(from_str("99999999999999999999"), from_str("1"))))
    print(to_str(mul(from_str("123456789123456789"), from_str("987654321987654321"))))
    print(to_str(factorial(30)))
    let a = from_str("0")
    let b = from_str("1")
    for i in range(0, 150) {
        let t = add(a, b)
        a = b
        b = t
    }
    print(to_str(a))
}
