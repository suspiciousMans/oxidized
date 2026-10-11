fn bfs(adj, start, n) {
    let dist = []
    for i in range(0, n) { dist = push(dist, -1) }
    dist[start] = 0
    let queue = [start]
    let head = 0
    while head < len(queue) {
        let u = queue[head]
        head += 1
        for v in adj[u] {
            if dist[v] == -1 {
                dist[v] = dist[u] + 1
                queue = push(queue, v)
            }
        }
    }
    return dist
}

fn dijkstra(edges, src, n) {
    let inf = 1000000
    let dist = []
    let done = []
    for i in range(0, n) {
        dist = push(dist, inf)
        done = push(done, false)
    }
    dist[src] = 0
    for round in range(0, n) {
        let best = -1
        for i in range(0, n) {
            if !done[i] && dist[i] < inf {
                if best == -1 || dist[i] < dist[best] { best = i }
            }
        }
        if best == -1 { break }
        done[best] = true
        for e in edges {
            let (a, b, w) = e
            if a == best && dist[a] + w < dist[b] {
                dist[b] = dist[a] + w
            }
        }
    }
    return dist
}

fn toposort(adj, n) {
    let indeg = []
    for i in range(0, n) { indeg = push(indeg, 0) }
    for u in range(0, n) {
        for v in adj[u] { indeg[v] += 1 }
    }
    let ready = []
    for i in range(0, n) {
        if indeg[i] == 0 { ready = push(ready, i) }
    }
    let order = []
    while len(ready) > 0 {
        let u = ready[0]
        ready = slice(ready, 1, len(ready))
        order = push(order, u)
        for v in adj[u] {
            indeg[v] -= 1
            if indeg[v] == 0 { ready = push(ready, v) }
        }
    }
    return order
}

fn main() {
    let adj = [[1, 2], [3], [3, 4], [5], [5], []]
    print(bfs(adj, 0, 6))
    print(toposort(adj, 6))
    let edges = [(0, 1, 7), (0, 2, 9), (0, 5, 14), (1, 2, 10), (1, 3, 15), (2, 3, 11), (2, 5, 2), (3, 4, 6), (5, 4, 9)]
    print(dijkstra(edges, 0, 6))
    print(join(dijkstra(edges, 3, 6), ","))
}
