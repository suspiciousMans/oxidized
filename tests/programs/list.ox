
struct Node { val: Int, next: Box<Node> }
fn sum(n) {
    let total = 0
    let cur = n
    while cur != None {
        total = total + cur.val
        cur = cur.next
    }
    return total
}
fn build(k: Int) {
    let head = None
    for i in 0..k { head = Node(val: i + 1, next: head) }
    return head
}
fn main() { print(sum(build(10))) }
