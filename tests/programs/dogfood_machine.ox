enum State {
    Idle,
    Running(Int),
    Done(String),
}

fn step(s, tick) {
    return match s {
        State::Idle() => State::Running(0),
        State::Running(n) => {
            if n + tick >= 10 {
                State::Done("finished at {n + tick}")
            } else {
                State::Running(n + tick)
            }
        },
        State::Done(msg) => State::Done(msg),
    }
}

fn show(s) {
    return match s {
        State::Idle() => "idle",
        State::Running(n) => "running {n}",
        State::Done(m) => "done: {m}",
    }
}

fn main() {
    let s = State::Idle()
    let tick = 3
    let i = 0
    while i < 7 {
        print(show(s))
        s = step(s, tick)
        i += 1
    }
}
