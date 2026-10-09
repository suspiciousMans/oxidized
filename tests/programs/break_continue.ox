fn main() {
    let i = 0
    let odd_sum = 0
    while true {
        i = i + 1
        if i > 10 { break }
        if i % 2 == 0 { continue }
        odd_sum = odd_sum + i
    }
    print(odd_sum)
    let found = -1
    for k in 0..100 {
        if k * k > 200 { found = k; break }
    }
    print(found)
}
