fn bsearch(xs, target: Int) -> Int {
    let lo = 0
    let hi = len(xs) - 1
    while lo <= hi {
        let mid = (lo + hi) / 2
        if xs[mid] == target { return mid }
        if xs[mid] < target { lo = mid + 1 } else { hi = mid - 1 }
    }
    return 0 - 1
}
fn main() {
    let xs = [1, 3, 5, 7, 9, 11]
    print(bsearch(xs, 7), bsearch(xs, 4), bsearch(xs, 1))
}
