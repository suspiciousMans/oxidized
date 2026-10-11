enum Tx {
    Deposit(Int),
    Withdraw(Int),
    Transfer(String, Int),
}

trait Auditable {
    fn audit(self) -> String
    fn flagged(self) -> Bool { return false }
}

struct Account { owner: String, balance: Int, history: List }

impl Auditable for Account {
    fn audit(self) -> String { return "{self.owner}: {self.balance} after {len(self.history)} txs" }
    fn flagged(self) -> Bool { return self.balance < 0 || len(self.history) > 4 }
}

impl Account {
    fn apply(self, tx) {
        let res = match tx {
            Tx::Deposit(n) => {
                self.balance += n
                Result::Ok(self.balance)
            },
            Tx::Withdraw(n) => {
                if n > self.balance {
                    Result::Err("insufficient: need {n}, have {self.balance}")
                } else {
                    self.balance -= n
                    Result::Ok(self.balance)
                }
            },
            Tx::Transfer(to, n) => {
                if n > self.balance {
                    Result::Err("cannot transfer {n} to {to}")
                } else {
                    self.balance -= n
                    Result::Ok(self.balance)
                }
            },
        }
        if is_ok(res) { self.history = push(self.history, tx) }
        return res
    }
}

fn main() {
    let acct = Account(owner: "ann", balance: 100, history: [])
    let txs = [Tx::Deposit(50), Tx::Withdraw(30), Tx::Withdraw(500), Tx::Transfer("bob", 70), Tx::Transfer("cy", 100), Tx::Deposit(5), Tx::Deposit(5)]
    let errors = 0
    for tx in txs {
        match acct.apply(tx) {
            Result::Ok(b) => print("ok -> {b}"),
            Result::Err(e) => {
                errors += 1
                print("error: {e}")
            },
        }
    }
    print(acct.audit())
    print(acct.flagged())
    print("errors={errors}")
    print(acct.history)
}
