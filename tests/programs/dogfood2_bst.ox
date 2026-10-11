struct Node { key: Int, left: Box<Node>, right: Box<Node> }

fn insert(n, k) {
    if n == None { return Node(key: k, left: None, right: None) }
    if k < n.key {
        n.left = insert(n.left, k)
    } else if k > n.key {
        n.right = insert(n.right, k)
    }
    return n
}

fn inorder(n, out) {
    if n == None { return out }
    out = inorder(n.left, out)
    out = push(out, n.key)
    return inorder(n.right, out)
}

fn height(n) {
    if n == None { return 0 }
    return 1 + max(height(n.left), height(n.right))
}

fn contains_key(n, k) {
    let cur = n
    while cur != None {
        if k == cur.key { return true }
        if k < cur.key { cur = cur.left } else { cur = cur.right }
    }
    return false
}

fn main() {
    let root = None
    for k in [50, 30, 70, 20, 40, 60, 80, 30, 65, 10] {
        root = insert(root, k)
    }
    print(inorder(root, []))
    print(height(root))
    print(contains_key(root, 65))
    print(contains_key(root, 66))
    print(sum(inorder(root, [])))
}
