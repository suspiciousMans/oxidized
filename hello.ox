// hello.ox — v1 end-to-end example
fn greet(name) {
    print("Hello, " + name + "!")
}

fn main() {
    let x = 5
    let y: i32 = 10
    print(x + y)

    greet("world")

    if x > 0 {
        print("positive")
    } else {
        print("non-positive")
    }

    let i = 0
    while i < 3 {
        print(i)
        i = i + 1
    }
}
