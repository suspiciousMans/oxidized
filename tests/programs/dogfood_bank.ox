trait Account {
    fn balance(self) -> Int
    fn describe(self) -> String
}

struct Checking { id: Int, bal: Int, overdraft: Int }
struct Savings { id: Int, bal: Int, rate: Int }

impl Account for Checking {
    fn balance(self) -> Int { return self.bal }
    fn describe(self) -> String { return "checking #{self.id}: {self.bal}" }
}

impl Account for Savings {
    fn balance(self) -> Int { return self.bal }
    fn describe(self) -> String { return "savings #{self.id}: {self.bal} @ {self.rate}%" }
}

impl Checking {
    fn withdraw(self, amt) {
        if self.bal + self.overdraft < amt {
            return Result::Err("insufficient funds in #{self.id}")
        }
        self.bal -= amt
        return Result::Ok(self.bal)
    }
}

impl Savings {
    fn accrue(self) {
        self.bal += self.bal * self.rate / 100
    }
}

fn total(accounts) {
    let t = 0
    for a in accounts {
        t += a.balance()
    }
    return t
}

fn main() {
    let c = Checking(id: 1, bal: 100, overdraft: 50)
    let s = Savings(id: 2, bal: 1000, rate: 5)
    print(match c.withdraw(120) { Result::Ok(b) => "ok {b}", Result::Err(e) => e })
    print(match c.withdraw(100) { Result::Ok(b) => "ok {b}", Result::Err(e) => e })
    s.accrue()
    s.accrue()
    let accounts = [c, s]
    for a in accounts {
        print(a.describe())
    }
    print(total(accounts))
}
