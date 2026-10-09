fn find_pair(xs, target: Int) -> (Int, Int) {
    for i in 0..len(xs) {
        for j in 0..len(xs) {
            if i < j {
                if xs[i] + xs[j] == target { return (i, j) }
            }
        }
    }
    return (0 - 1, 0 - 1)
}
fn main() {
    print(find_pair([2, 7, 11, 15], 9))
    print(find_pair([1, 2, 3], 100))
}
