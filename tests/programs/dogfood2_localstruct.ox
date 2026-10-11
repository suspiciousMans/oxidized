fn summarize(nums) {
    struct Stats { lo: Int, hi: Int, total: Int, n: Int }

    impl Stats {
        fn mean(self) -> Float { return self.total / self.n }
        fn spread(self) -> Int { return self.hi - self.lo }
    }

    let st = Stats(lo: nums[0], hi: nums[0], total: 0, n: 0)
    for x in nums {
        st.lo = min(st.lo, x)
        st.hi = max(st.hi, x)
        st.total += x
        st.n += 1
    }
    return "lo={st.lo} hi={st.hi} spread={st.spread()} mean={st.mean()}"
}

fn histogram(words) {
    let counts = map_new()
    for w in words {
        if map_has(counts, w) {
            counts[w] += 1
        } else {
            counts[w] = 1
        }
    }
    let keys = sort(map_keys(counts))
    let lines = []
    for k in keys {
        let bar = ""
        for i in range(0, counts[k]) { bar += "#" }
        lines = push(lines, "{k}: {bar}")
    }
    return lines
}

fn main() {
    print(summarize([4, 9, 1, 7, 3]))
    print(summarize([10]))
    for l in histogram(split("a b a c b a d", " ")) { print(l) }
}
