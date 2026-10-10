fn make_grid(rows) {
    let g = []
    for r in rows {
        let line = []
        for c in chars(r) { line = push(line, if c == "#" { 1 } else { 0 }) }
        g = push(g, line)
    }
    return g
}

fn neighbors(g, r, c) {
    let n = 0
    let h = len(g)
    let w = len(g[0])
    for dr in [-1, 0, 1] {
        for dc in [-1, 0, 1] {
            if dr == 0 && dc == 0 { continue }
            let rr = (r + dr + h) % h
            let cc = (c + dc + w) % w
            n += g[rr][cc]
        }
    }
    return n
}

fn step(g) {
    let out = []
    for r in range(0, len(g)) {
        let line = []
        for c in range(0, len(g[0])) {
            let n = neighbors(g, r, c)
            let alive = g[r][c] == 1
            let next = 0
            if alive && (n == 2 || n == 3) { next = 1 }
            if !alive && n == 3 { next = 1 }
            line = push(line, next)
        }
        out = push(out, line)
    }
    return out
}

fn render(g) {
    let lines = []
    for row in g {
        let s = ""
        for v in row { s += if v == 1 { "#" } else { "." } }
        lines = push(lines, s)
    }
    return join(lines, "\n")
}

fn population(g) {
    let t = 0
    for row in g { t += sum(row) }
    return t
}

fn main() {
    let g = make_grid([".....", "..#..", "...#.", ".###.", "....."])
    for gen in range(0, 5) {
        print("gen {gen} pop {population(g)}")
        print(render(g))
        g = step(g)
    }
}
