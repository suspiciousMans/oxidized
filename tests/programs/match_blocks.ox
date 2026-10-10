enum Op { Push(Int), Pop(), Add() }

fn run_ops(ops) {
    let stack = []
    for op in ops {
        match op {
            Op::Push(n) => { stack = push(stack, n) },
            Op::Pop() => { stack = slice(stack, 0, len(stack) - 1) },
            Op::Add() => {
                let a = stack[len(stack) - 1]
                let b = stack[len(stack) - 2]
                stack = slice(stack, 0, len(stack) - 2)
                stack = push(stack, a + b)
            }
        }
    }
    return stack
}

// A block arm is an expression too: its value is its last expression.
fn classify(n: Int) -> String {
    let label = match n {
        0 => "zero",
        x => {
            let sq = x * x
            if sq > 50 { return "huge" }
            "square {sq}"
        }
    }
    return label
}

fn main() {
    print(run_ops([Op::Push(1), Op::Push(2), Op::Add(), Op::Push(10), Op::Pop()]))
    print(classify(0))
    print(classify(3))
    print(classify(9))
    let total = 0
    for i in 0..6 {
        match i % 3 {
            0 => { total = total + i; continue },
            1 => { print("one at {i}") },
            _ => { if i > 4 { break } }
        }
    }
    print(total)
}
