# Comprehensive demo of native mocking feature

fn native random_float() -> Float;
fn native get_seed() -> Int;

# Simple function that uses a native
fn generate_number(min: Int, max: Int) -> Int {
    let range = (max - min) as Float
    let raw = random_float()
    return min + (raw * range) as Int
}

# Mock both natives for testing
mock fn random_float() -> Float {
    return 0.75
}

mock fn get_seed() -> Int {
    return 42
}

# Test 1: function that uses mocked random_float
fn test_generate_number_uses_mock() {
    let result = generate_number(10, 20)
    # 10 + (0.75 * 10) = 10 + 7 = 17
    assert(result == 17)
}

# Test 2: function that uses mocked get_seed
fn test_get_seed_mock() {
    let seed = get_seed()
    assert(seed == 42)
}

# Test 3: multiple calls to the same mock
fn test_multiple_mock_calls() {
    let a = random_float()
    let b = random_float()
    # Both should return 0.75 (same mock)
    assert(a > 0.74 && a < 0.76)
    assert(b > 0.74 && b < 0.76)
}
