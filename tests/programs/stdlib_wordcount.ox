// Word count over a real temp file: write_file, append_file, read_file,
// split_lines, pad_left/pad_right, format_float, remove_file.
fn main() {
    let path = "/tmp/ox_stdlib_wordcount_corpus.txt"
    let first = write_file(path, "the quick brown fox\njumps over the lazy dog\n")
    if is_err(first) {
        print("cannot write")
        exit(1)
    }
    append_file(path, "the end\n\nthe fox returns\n")
    let counts = map_new()
    let total = 0
    for line in split_lines(unwrap(read_file(path))) {
        for w in split(trim(line), " ") {
            if w == "" { continue }
            total += 1
            if map_has(counts, w) { counts[w] += 1 } else { counts[w] = 1 }
        }
    }
    let rows = []
    for k in sort(map_keys(counts)) {
        rows = push(rows, (counts[k], k))
    }
    let ranked = sort_by(rows, fn(a, b) {
        if a[0] != b[0] { return b[0] - a[0] }
        if a[1] < b[1] { return -1 }
        return 1
    })
    for r in slice(ranked, 0, 5) {
        let share = format_float(float(r[0]) * 100.0 / float(total), 1)
        print(pad_right(r[1], 8, ".") + pad_left(str(r[0]), 3, " ") + pad_left(share, 7, " ") + "%")
    }
    print("total={total} distinct={len(ranked)} lines={len(split_lines(unwrap(read_file(path))))}")
    print(is_ok(remove_file(path)))
    print(file_exists(path))
    print(is_err(read_file(path)))
}
