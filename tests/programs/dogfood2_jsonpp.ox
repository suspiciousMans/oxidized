enum J {
    Null,
    Num(Int),
    Str(String),
    Arr(List),
    Obj(List),
}

fn indent(n) {
    let s = ""
    for i in range(0, n) { s += "  " }
    return s
}

fn render(j, depth) {
    return match j {
        J::Null() => "null",
        J::Num(n) => "{n}",
        J::Str(s) => "\"{s}\"",
        J::Arr(items) => {
            if len(items) == 0 { return "[]" }
            let parts = []
            for it in items {
                parts = push(parts, indent(depth + 1) + render(it, depth + 1))
            }
            "[\n" + join(parts, ",\n") + "\n" + indent(depth) + "]"
        },
        J::Obj(fields) => {
            if len(fields) == 0 { return "{{}}" }
            let parts = []
            for f in fields {
                let (k, v) = f
                parts = push(parts, indent(depth + 1) + "\"{k}\": " + render(v, depth + 1))
            }
            "{{\n" + join(parts, ",\n") + "\n" + indent(depth) + "}}"
        },
    }
}

fn depth_of(j) {
    return match j {
        J::Arr(items) => {
            let m = 0
            for it in items { m = max(m, depth_of(it)) }
            m + 1
        },
        J::Obj(fields) => {
            let m = 0
            for f in fields { m = max(m, depth_of(f.1)) }
            m + 1
        },
        _ => 0,
    }
}

fn main() {
    let doc = J::Obj([
        ("name", J::Str("ox")),
        ("version", J::Num(3)),
        ("tags", J::Arr([J::Str("fast"), J::Null(), J::Num(-7)])),
        ("empty", J::Arr([])),
        ("nested", J::Obj([("deep", J::Obj([("x", J::Num(1))])), ("none", J::Obj([]))])),
    ])
    print(render(doc, 0))
    print(depth_of(doc))
}
