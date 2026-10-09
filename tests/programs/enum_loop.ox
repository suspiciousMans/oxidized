enum Op { Push(Int), Pop(), Add() }
fn step(stack, op) {
    return match op {
        Op::Push(n) => push(stack, n),
        Op::Pop() => slice(stack, 0, len(stack) - 1),
        Op::Add() => push(slice(stack, 0, len(stack) - 2), stack[len(stack) - 1] + stack[len(stack) - 2])
    }
}
fn run(ops) {
    let stack = []
    for op in ops { stack = step(stack, op) }
    return stack
}
fn main() { print(run([Op::Push(1), Op::Push(2), Op::Add(), Op::Push(10), Op::Pop()])) }
