// Recursive data structures — a struct may refer back to its own type (or
// to another struct that refers back to it) as long as the reference is
// *indirect*. `Box<T>` is that marker: a `Box<Node>` field holds a
// reference to a `Node`, so the type has a finite size, while a bare
// `next: Node` field would make `Node` infinitely large and is rejected.
//
// `None` terminates a chain, and `x != None` tests for the end.

struct Node {
    val: Int,
    next: Box<Node>
}

struct Tree {
    val: Int,
    left: Box<Tree>,
    right: Box<Tree>
}

// Field types resolve in a second pass, so `Outer` can name `Inner` before
// `Inner` is declared.
struct Outer {
    inner: Box<Inner>
}

struct Inner {
    label: String
}

fn list_sum(head) -> Int {
    let cur = head
    let total = 0
    while cur != None {
        total = total + cur.val
        cur = cur.next
    }
    return total
}

fn list_len(head) -> Int {
    let cur = head
    let n = 0
    while cur != None {
        n = n + 1
        cur = cur.next
    }
    return n
}

fn tree_sum(t) -> Int {
    if t == None {
        return 0
    }
    return t.val + tree_sum(t.left) + tree_sum(t.right)
}

fn tree_depth(t) -> Int {
    if t == None {
        return 0
    }
    let l = tree_depth(t.left)
    let r = tree_depth(t.right)
    if l > r {
        return l + 1
    }
    return r + 1
}

fn main() {
    // A three-element linked list, built tail-first.
    let third = Node(val: 3, next: None)
    let second = Node(val: 2, next: third)
    let first = Node(val: 1, next: second)

    print(list_len(first))
    print(list_sum(first))
    print(first.next.next.val)

    // A binary tree of depth 3.
    let leaf_a = Tree(val: 1, left: None, right: None)
    let leaf_b = Tree(val: 2, left: None, right: None)
    let branch = Tree(val: 3, left: leaf_a, right: leaf_b)
    let root = Tree(val: 4, left: branch, right: None)

    print(tree_sum(root))
    print(tree_depth(root))

    let o = Outer(inner: Inner(label: "nested"))
    print(o.inner.label)
}
