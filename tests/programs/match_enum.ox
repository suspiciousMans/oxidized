
enum Expr { Num(Int), Add(Int, Int), Neg(Int) }
fn eval(e) {
    return match e {
        Expr::Num(n) => n,
        Expr::Add(a, b) => a + b,
        Expr::Neg(n) => 0 - n
    }
}
fn main() {
    print(eval(Expr::Num(4)))
    print(eval(Expr::Add(2, 3)))
    print(eval(Expr::Neg(7)))
    let r = checked_div(10, 0)
    print(is_err(r))
    print(unwrap_or(checked_div(10, 2), 0))
}
