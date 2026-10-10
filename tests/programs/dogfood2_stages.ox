trait State {
    fn name(self) -> String
    fn next(self, input: String) -> String
    fn terminal(self) -> Bool { return false }
}

struct Idle { n: Int }
struct Active { n: Int }
struct Done { n: Int }

impl State for Idle {
    fn name(self) -> String { return "idle" }
    fn next(self, input: String) -> String {
        if input == "start" { return "active" }
        return "idle"
    }
}
impl State for Active {
    fn name(self) -> String { return "active" }
    fn next(self, input: String) -> String {
        if input == "stop" { return "done" }
        if input == "reset" { return "idle" }
        return "active"
    }
}
impl State for Done {
    fn name(self) -> String { return "done" }
    fn next(self, input: String) -> String { return "done" }
    fn terminal(self) -> Bool { return true }
}

fn make(name) {
    return match name {
        "idle" => Idle(n: 0),
        "active" => Active(n: 1),
        _ => Done(n: 2),
    }
}

fn run(inputs) {
    let cur = make("idle")
    let trace = [cur.name()]
    for inp in inputs {
        if cur.terminal() { break }
        let nm = cur.next(inp)
        cur = make(nm)
        trace = push(trace, nm)
    }
    return join(trace, " > ")
}

fn main() {
    print(run(["x", "start", "y", "reset", "start", "stop", "start"]))
    print(run(["start"]))
    print(run([]))
}
