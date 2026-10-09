
fn main() {
    let words = split("the quick brown fox", " ")
    let caps = []
    for w in words { caps = push(caps, upper(slice(w, 0, 1)) + slice(w, 1, len(w))) }
    print(join(caps, " "))
    print("{len(words)} words, longest has {max(len(words[0]), len(words[1]))} letters")
    print(replace("a-b-c", "-", "+"))
    print(contains("hello", "ell"), starts_with("hello", "he"), ends_with("hello", "lo"))
}
