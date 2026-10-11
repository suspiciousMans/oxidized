# Expression-tree simplifier and evaluator built on nested patterns,
# struct-style variants, tuple patterns and guards.
enum Ex {
    Num(Int),
    Neg(Ex),
    Add(Ex, Ex),
    Mul(Ex, Ex),
    Var { name: String },
    Let { name: String, value: Ex, body: Ex },
}

fn simplify(e) {
    return match e {
        Ex::Add(Ex::Num(0), r) => simplify(r),
        Ex::Add(l, Ex::Num(0)) => simplify(l),
        Ex::Mul(Ex::Num(1), r) => simplify(r),
        Ex::Mul(l, Ex::Num(1)) => simplify(l),
        Ex::Mul(Ex::Num(0), _) => Ex::Num(0),
        Ex::Mul(_, Ex::Num(0)) => Ex::Num(0),
        Ex::Neg(Ex::Neg(inner)) => simplify(inner),
        Ex::Neg(inner) => Ex::Neg(simplify(inner)),
        Ex::Add(l, r) => Ex::Add(simplify(l), simplify(r)),
        Ex::Mul(l, r) => Ex::Mul(simplify(l), simplify(r)),
        Ex::Let { name, value, body } => Ex::Let(name: name, value: simplify(value), body: simplify(body)),
        other => other
    }
}

fn lookup(env, key) {
    for pair in env {
        match pair {
            (k, v) if k == key => { return v },
            _ => {}
        }
    }
    return 0
}

fn eval(e, env) {
    return match e {
        Ex::Num(n) => n,
        Ex::Neg(inner) => 0 - eval(inner, env),
        Ex::Add(l, r) => eval(l, env) + eval(r, env),
        Ex::Mul(l, r) => eval(l, env) * eval(r, env),
        Ex::Var { name } => lookup(env, name),
        Ex::Let { name, value, body } => eval(body, push(env, (name, eval(value, env))))
    }
}

fn show(e) {
    return match e {
        Ex::Num(n) if n < 0 => "({n})",
        Ex::Num(n) => "{n}",
        Ex::Neg(inner) => "-" + show(inner),
        Ex::Add(l, r) => "(" + show(l) + " + " + show(r) + ")",
        Ex::Mul(l, r) => show(l) + " * " + show(r),
        Ex::Var { name } => name,
        Ex::Let { name: n, value, body } => "let " + n + " = " + show(value) + " in " + show(body)
    }
}

fn main() {
    let tree = Ex::Let(
        name: "x",
        value: Ex::Add(Ex::Num(0), Ex::Mul(Ex::Num(1), Ex::Num(7))),
        body: Ex::Add(
            Ex::Mul(Ex::Var(name: "x"), Ex::Neg(Ex::Neg(Ex::Num(3)))),
            Ex::Mul(Ex::Num(0), Ex::Var(name: "y"))
        )
    )
    print(show(tree))
    let small = simplify(tree)
    print(show(small))
    print(eval(tree, []))
    print(eval(small, []))
    print(show(Ex::Add(Ex::Num(-4), Ex::Neg(Ex::Num(2)))))
    print(eval(Ex::Neg(Ex::Add(Ex::Num(5), Ex::Num(-9))), []))
}
