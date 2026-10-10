fn insertion_sort(xs) {
    let a = xs
    for i in range(1, len(a)) {
        let key = a[i]
        let j = i - 1
        while j >= 0 && a[j] > key {
            a[j + 1] = a[j]
            j -= 1
        }
        a[j + 1] = key
    }
    return a
}

fn merge(l, r) {
    let out = []
    let i = 0
    let j = 0
    while i < len(l) && j < len(r) {
        if l[i] <= r[j] {
            out = push(out, l[i])
            i += 1
        } else {
            out = push(out, r[j])
            j += 1
        }
    }
    while i < len(l) {
        out = push(out, l[i])
        i += 1
    }
    while j < len(r) {
        out = push(out, r[j])
        j += 1
    }
    return out
}

fn merge_sort(xs) {
    if len(xs) <= 1 {
        return xs
    }
    let mid = len(xs) / 2
    return merge(merge_sort(slice(xs, 0, mid)), merge_sort(slice(xs, mid, len(xs))))
}

fn quick_sort(xs) {
    if len(xs) <= 1 {
        return xs
    }
    let pivot = xs[0]
    let less = []
    let more = []
    for i in range(1, len(xs)) {
        if xs[i] < pivot {
            less = push(less, xs[i])
        } else {
            more = push(more, xs[i])
        }
    }
    return merge(merge(quick_sort(less), [pivot]), quick_sort(more))
}

fn binary_search(xs, target) {
    let lo = 0
    let hi = len(xs) - 1
    while lo <= hi {
        let mid = (lo + hi) / 2
        if xs[mid] == target {
            return mid
        } else if xs[mid] < target {
            lo = mid + 1
        } else {
            hi = mid - 1
        }
    }
    return -1
}

fn main() {
    let data = [38, 27, 43, 3, 9, 82, 10, 3, -5, 0]
    print(insertion_sort(data))
    print(merge_sort(data))
    print(quick_sort(data))
    print(data)
    let s = merge_sort(data)
    print(binary_search(s, 43))
    print(binary_search(s, 44))
    let big = []
    let seed = 12345
    for i in range(0, 2000) {
        seed = (seed * 1103515245 + 12345) % 2147483648
        big = push(big, seed % 1000)
    }
    let sorted_big = merge_sort(big)
    let ok = true
    for i in range(1, len(sorted_big)) {
        if sorted_big[i - 1] > sorted_big[i] {
            ok = false
        }
    }
    print(ok)
    print(sorted_big[0])
    print(sorted_big[1999])
}
