# Parse comma-separated numbers and sum them, propagating failures with `?`.
fn parse_all(text) {
    let total = 0
    for part in split(text, ",") {
        let n = parse_int(trim(part))?
        total = checked_add(total, n)?
    }
    return Result::Ok(total)
}

fn average(text) {
    let total = parse_all(text)?
    let count = len(split(text, ","))
    let avg = checked_div(total, count - 1)?
    return Result::Ok(avg)
}

fn digit_at(s, i) {
    let c = try_index(s, i)?
    let code = try_ord(c)?
    return Result::Ok(code - 48)
}

fn describe(label, r) {
    let line = match r {
        Result::Ok(v) => "ok " + str(v),
        Result::Err(e) => "err " + e
    }
    print(label + ": " + line)
}

fn main() {
    describe("sum", parse_all("1, 2, 3, 40"))
    describe("bad", parse_all("1, two, 3"))
    describe("avg", average("10,20,30,45"))
    describe("div0", average("7"))
    describe("digit", digit_at("90210", 3))
    describe("range", digit_at("90210", 9))
    let safe = unwrap_or_else(parse_all("5,x"), fn(e) { return len(e) })
    print(safe)
    describe("mapped", map_err(parse_int("q"), fn(e) { return "wrapped: " + e }))
    describe("opt", ok_or(None, "nothing here"))
    let failed = parse_all("7,8,oops")
    if is_err(failed) {
        print("giving up")
    }
}
