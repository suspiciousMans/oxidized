fn make_grid(w, h) {
    let g = []
    for y in range(0, h) {
        let row = []
        for x in range(0, w) {
            row = push(row, 0)
        }
        g = push(g, row)
    }
    return g
}

fn neighbors(g, x, y, w, h) {
    let count = 0
    for dy in range(-1, 2) {
        for dx in range(-1, 2) {
            if dx == 0 && dy == 0 {
                continue
            }
            let nx = x + dx
            let ny = y + dy
            if nx >= 0 && nx < w && ny >= 0 && ny < h {
                count += g[ny][nx]
            }
        }
    }
    return count
}

fn step(g, w, h) {
    let next = make_grid(w, h)
    for y in range(0, h) {
        for x in range(0, w) {
            let n = neighbors(g, x, y, w, h)
            if g[y][x] == 1 && (n == 2 || n == 3) {
                next[y][x] = 1
            } else if g[y][x] == 0 && n == 3 {
                next[y][x] = 1
            }
        }
    }
    return next
}

fn render(g) {
    let lines = []
    for row in g {
        let s = ""
        for c in row {
            if c == 1 {
                s += "#"
            } else {
                s += "."
            }
        }
        lines = push(lines, s)
    }
    return join(lines, "\n")
}

fn main() {
    let w = 6
    let h = 6
    let g = make_grid(w, h)
    g[0][1] = 1
    g[1][2] = 1
    g[2][0] = 1
    g[2][1] = 1
    g[2][2] = 1
    for gen in range(0, 4) {
        print("gen {gen}")
        print(render(g))
        g = step(g, w, h)
    }
}
