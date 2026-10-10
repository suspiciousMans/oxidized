enum Tok {
    Num(Float),
    Op(String),
    LParen,
    RParen,
}

fn is_digit(c) {
    return contains("0123456789.", c)
}

fn tokenize(src) {
    let toks = []
    let i = 0
    let n = len(src)
    while i < n {
        let c = slice(src, i, i + 1)
        if c == " " {
            i += 1
        } else if is_digit(c) {
            let j = i
            while j < n && is_digit(slice(src, j, j + 1)) {
                j += 1
            }
            toks = push(toks, Tok::Num(unwrap(parse_float(slice(src, i, j)))))
            i = j
        } else if c == "(" {
            toks = push(toks, Tok::LParen())
            i += 1
        } else if c == ")" {
            toks = push(toks, Tok::RParen())
            i += 1
        } else {
            toks = push(toks, Tok::Op(c))
            i += 1
        }
    }
    return toks
}

struct Parser {
    toks: List,
    pos: Int,
}

impl Parser {
    fn peek(self) {
        if self.pos < len(self.toks) {
            return self.toks[self.pos]
        }
        return Tok::Op("end")
    }

    fn next(self) {
        let t = self.peek()
        self.pos += 1
        return t
    }

    fn expr(self) {
        let lhs = self.term()
        while true {
            let t = self.peek()
            let op = match t {
                Tok::Op(o) => o,
                Tok::Num(x) => "",
                Tok::LParen() => "",
                Tok::RParen() => "",
            }
            if op == "+" {
                self.next()
                lhs = lhs + self.term()
            } else if op == "-" {
                self.next()
                lhs = lhs - self.term()
            } else {
                break
            }
        }
        return lhs
    }

    fn term(self) {
        let lhs = self.factor()
        while true {
            let t = self.peek()
            let op = match t {
                Tok::Op(o) => o,
                Tok::Num(x) => "",
                Tok::LParen() => "",
                Tok::RParen() => "",
            }
            if op == "*" {
                self.next()
                lhs = lhs * self.factor()
            } else if op == "/" {
                self.next()
                lhs = lhs / self.factor()
            } else {
                break
            }
        }
        return lhs
    }

    fn factor(self) {
        let t = self.next()
        return match t {
            Tok::Num(x) => x,
            Tok::LParen() => {
                let v = self.expr()
                self.next()
                v
            },
            Tok::Op(o) => 0.0 - self.factor(),
            Tok::RParen() => 0.0,
        }
    }
}

fn eval(src) {
    let p = Parser(toks: tokenize(src), pos: 0)
    return p.expr()
}

fn main() {
    let tests = ["1 + 2 * 3", "(1 + 2) * 3", "10 / 4 - 1", "2 * (3 + 4) * 5", "-3 + 5", "1.5 * 4"]
    for t in tests {
        print("{t} = {eval(t)}")
    }
}
