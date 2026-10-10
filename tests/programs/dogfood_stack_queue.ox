struct Stack { items: List }

impl Stack {
    fn push_item(self, x) { self.items = push(self.items, x) }
    fn pop_item(self) {
        if len(self.items) == 0 {
            return Result::Err("empty stack")
        }
        let top = self.items[len(self.items) - 1]
        self.items = slice(self.items, 0, len(self.items) - 1)
        return Result::Ok(top)
    }
    fn size(self) { return len(self.items) }
}

struct Queue { items: List, head: Int }

impl Queue {
    fn enqueue(self, x) { self.items = push(self.items, x) }
    fn dequeue(self) {
        if self.head >= len(self.items) {
            return Result::Err("empty queue")
        }
        let x = self.items[self.head]
        self.head += 1
        return Result::Ok(x)
    }
}

fn balanced(s) {
    let st = Stack(items: [])
    for c in chars(s) {
        if c == "(" || c == "[" || c == "{{" {
            st.push_item(c)
        } else if c == ")" || c == "]" || c == "}}" {
            let r = st.pop_item()
            let want = match r {
                Result::Ok(top) => top,
                Result::Err(e) => "",
            }
            let ok = (c == ")" && want == "(") || (c == "]" && want == "[") || (c == "}}" && want == "{{")
            if !ok {
                return false
            }
        }
    }
    return st.size() == 0
}

fn main() {
    print(balanced("{{[()]}}"))
    print(balanced("{{[(])}}"))
    print(balanced("(("))
    let q = Queue(items: [], head: 0)
    for i in range(1, 4) { q.enqueue(i * 10) }
    for i in range(0, 4) {
        print(match q.dequeue() { Result::Ok(x) => "got {x}", Result::Err(e) => e })
    }
}
