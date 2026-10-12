fn native host_rng() -> Int;

fn simple_game(seed: Int) -> Int {
    return seed + host_rng()
}

mock fn host_rng() -> Int {
    return 5
}

fn test_game_with_rng() {
    let result = simple_game(10)
    assert(result == 15)
}
