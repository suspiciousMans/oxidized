struct Cell {
    value: Int,
    marked: Bool,
}

struct Board {
    cells: List,
    size: Int,
}

impl Board {
    fn set(self, r, c, v) {
        self.cells[r][c] = v
    }

    fn bump(self, r, c) {
        self.cells[r][c] += 1
    }

    fn sum(self) {
        let total = 0
        for row in self.cells {
            for v in row {
                total += v
            }
        }
        return total
    }
}

fn transpose(m, n) {
    let out = [[0, 0, 0], [0, 0, 0], [0, 0, 0]]
    for i in range(0, n) {
        for j in range(0, n) {
            out[j][i] = m[i][j]
        }
    }
    return out
}

fn main() {
    let xs = [5, 4, 3, 2, 1]
    let i = 0
    while i < 5 {
        xs[i] *= 2
        i += 1
    }
    xs[0] = xs[4]
    xs[xs[0] - 1] = 100
    print(xs)

    let m = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
    print(transpose(m, 3))
    m[1][1] = 0
    print(m[1])

    let b = Board(cells: [[0, 0], [0, 0]], size: 2)
    b.set(0, 1, 7)
    b.bump(0, 1)
    b.bump(1, 0)
    print(b.sum())

    let cells = [Cell(value: 1, marked: false), Cell(value: 2, marked: false)]
    cells[1].marked = true
    cells[0].value += 10
    print(cells[0].value)
    print(cells[1].marked)

    let copy = xs
    copy[0] = -1
    print(xs[0])
    print(copy[0])
}
