struct Rec { name: String, age: Int, score: Float }

fn parse_line(line) {
    let parts = split(trim(line), ",")
    if len(parts) != 3 { return Result::Err("bad field count in '{line}'") }
    let age = parse_int(trim(parts[1]))
    let score = parse_float(trim(parts[2]))
    return match age {
        Result::Err(e) => Result::Err("bad age: {trim(parts[1])}"),
        Result::Ok(a) => match score {
            Result::Err(e) => Result::Err("bad score: {trim(parts[2])}"),
            Result::Ok(s) => Result::Ok(Rec(name: trim(parts[0]), age: a, score: s)),
        },
    }
}

fn main() {
    let text = "alice, 30, 88.5\nbob, x, 70\ncarol,41,92.25\n  dave , 25 , 61.0 \nerin,1\nfrank,33,abc"
    let good = []
    for line in split(text, "\n") {
        match parse_line(line) {
            Result::Ok(r) => { good = push(good, r) },
            Result::Err(m) => print("skip: {m}"),
        }
    }
    let total = 0.0
    let ages = 0
    for r in good {
        print("{r.name}|{r.age}|{r.score}")
        total += r.score
        ages += r.age
    }
    print("n={len(good)} avg_score={total / (len(good) as Float)} avg_age={ages / len(good)}")
    let names = []
    for r in good { names = push(names, upper(r.name)) }
    print(join(reverse(sort(names)), ";"))
}
