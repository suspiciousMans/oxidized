fn bump_all(xs: List, by) {
    let i = 0
    while i < len(xs) {
        xs[i] += by
        i += 1
    }
    return xs
}

fn main() {
    let scores: List = [10, 20, 30]
    scores[1] = 25
    scores[0] *= 2
    print(scores)

    let grid: List = [[0, 0, 0], [0, 0, 0]]
    for r in range(0, 2) {
        for c in range(0, 3) {
            grid[r][c] = r * 3 + c
        }
    }
    print(grid)

    let bumped = bump_all(scores, 5)
    print(bumped)
    print(scores)

    let ratio = 1.5
    let scale = 2.5
    ratio *= scale
    print(ratio)
}
