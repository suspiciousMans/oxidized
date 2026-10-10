fn merge_sort(xs) {
    if len(xs) <= 1 { return xs }
    let mid = len(xs) / 2
    let l = merge_sort(slice(xs, 0, mid))
    let r = merge_sort(slice(xs, mid, len(xs)))
    let out = []
    let i = 0
    let j = 0
    while i < len(l) && j < len(r) {
        if l[i] <= r[j] { out = push(out, l[i]); i += 1 } else { out = push(out, r[j]); j += 1 }
    }
    while i < len(l) { out = push(out, l[i]); i += 1 }
    while j < len(r) { out = push(out, r[j]); j += 1 }
    return out
}

fn quicksort(xs) {
    if len(xs) <= 1 { return xs }
    let p = xs[0]
    let lo = []
    let hi = []
    for i in range(1, len(xs)) {
        if xs[i] < p { lo = push(lo, xs[i]) } else { hi = push(hi, xs[i]) }
    }
    let out = quicksort(lo)
    out = push(out, p)
    for h in quicksort(hi) { out = push(out, h) }
    return out
}

fn bsearch(xs, target) {
    let lo = 0
    let hi = len(xs) - 1
    while lo <= hi {
        let mid = (lo + hi) / 2
        if xs[mid] == target { return mid }
        if xs[mid] < target { lo = mid + 1 } else { hi = mid - 1 }
    }
    return -1
}

fn bubble_swaps(xs) {
    let a = xs
    let swaps = 0
    let n = len(a)
    for i in range(0, n) {
        for j in range(0, n - 1 - i) {
            if a[j] > a[j + 1] {
                let t = a[j]
                a[j] = a[j + 1]
                a[j + 1] = t
                swaps += 1
            }
        }
    }
    return swaps
}

fn lcg(seed) { return (seed * 1103515245 + 12345) % 2147483648 }

fn main() {
    let data = []
    let s = 42
    for i in range(0, 20) {
        s = lcg(s)
        data = push(data, s % 100)
    }
    print(data)
    let a = merge_sort(data)
    print(a)
    print(a == quicksort(data))
    print(a == sort(data))
    print(bubble_swaps(data))
    print(data[0])
    print(bsearch(a, a[7]) <= 7)
    print(bsearch(a, 1000))
}
