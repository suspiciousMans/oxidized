enum Tok {
    Num(Int),
    Op(String),
    LP,
    RP,
}

fn tokenize(src) {
    let toks = []
    let i = 0
    let cs = chars(src)
    while i < len(cs) {
        let c = cs[i]
        if c == " " {
            i += 1
        } else if contains("0123456789", c) {
            let n = 0
            while i < len(cs) && contains("0123456789", cs[i]) {
                n = n * 10 + (cs[i] as Int)
                i += 1
            }
            toks = push(toks, Tok::Num(n))
        } else if c == "(" {
            toks = push(toks, Tok::LP())
            i += 1
        } else if c == ")" {
            toks = push(toks, Tok::RP())
            i += 1
        } else {
            toks = push(toks, Tok::Op(c))
            i += 1
        }
    }
    return toks
}

struct Parser { toks: List, pos: Int }

impl Parser {
    fn peek(self) {
        if self.pos < len(self.toks) { return self.toks[self.pos] }
        return None
    }
    fn expr(self) {
        let v = self.term()
        while true {
            let t = self.peek()
            let op = match t {
                Tok::Op(o) => o,
                _ => "",
            }
            if op == "+" {
                self.pos += 1
                v = v + self.term()
            } else if op == "-" {
                self.pos += 1
                v = v - self.term()
            } else {
                break
            }
        }
        return v
    }
    fn term(self) {
        let v = self.factor()
        while true {
            let op = match self.peek() {
                Tok::Op(o) => o,
                _ => "",
            }
            if op == "*" {
                self.pos += 1
                v = v * self.factor()
            } else if op == "/" {
                self.pos += 1
                v = v / self.factor()
            } else {
                break
            }
        }
        return v
    }
    fn factor(self) {
        let t = self.peek()
        self.pos += 1
        return match t {
            Tok::Num(n) => n,
            Tok::LP() => {
                let v = self.expr()
                self.pos += 1
                v
            },
            Tok::Op(o) => -self.factor(),
            _ => 0,
        }
    }
}

fn eval(src) {
    let p = Parser(toks: tokenize(src), pos: 0)
    return p.expr()
}

fn main() {
    for s in ["1 + 2 * 3", "(1 + 2) * 3", "100 / 7 - 3", "2 * (3 + (4 - 1)) * 5", "-4 + 10", "12345 * 6789"] {
        print("{s} = {eval(s)}")
    }
}
