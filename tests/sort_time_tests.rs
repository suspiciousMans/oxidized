// Tests for sort, sort_by, sort_by_key, reverse, and time builtins
// Expected values generated from Python as oracle

fn main() {
    // Test sort
    test_sort_ints()
    test_sort_strings()
    test_sort_empty()
    test_reverse_list()
    test_reverse_string()
}

fn test_sort_ints() {
    let result = sort([3, 1, 4, 1, 5, 9, 2, 6])
    assert_eq(result, [1, 1, 2, 3, 4, 5, 6, 9])
}

fn test_sort_strings() {
    let result = sort(["dog", "cat", "apple", "banana"])
    assert_eq(result, ["apple", "banana", "cat", "dog"])
}

fn test_sort_empty() {
    let result = sort([])
    assert_eq(result, [])
}

fn test_reverse_list() {
    let result = reverse([1, 2, 3, 4, 5])
    assert_eq(result, [5, 4, 3, 2, 1])
}

fn test_reverse_string() {
    let result = reverse("hello")
    assert_eq(result, "olleh")
}
