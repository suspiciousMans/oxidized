fn main() {
    let m = map_new()
    let x = 12345
    let i = 0
    while i < 4000 {
        x = (x * 1103515245 + 12345) % 2147483648
        let k = x % 700
        if x % 3 == 0 {
            m = map_remove(m, k)
        } else {
            m[k] = i
        }
        i = i + 1
    }
    let keys = map_keys(m)
    let sum = 0
    for k in keys { sum = sum + m[k] }
    print(len(m), sum)
    print(slice(keys, 0, 8))
    let t = map_set(map_new(), (1, "a"), "tuple")
    t[(2, "b")] = "second"
    t[2.0] = "float-as-int"
    print(t[(1, "a")], t[(2, "b")], t[2], map_has(t, 3))
}
