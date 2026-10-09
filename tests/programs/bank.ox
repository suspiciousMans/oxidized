struct Account { owner: String, balance: Int }
impl Account {
    fn deposit(self, n: Int) { self.balance = self.balance + n }
    fn withdraw(self, n: Int) -> Bool {
        if n > self.balance { return false }
        self.balance = self.balance - n
        return true
    }
    fn report(self) -> String { return "{self.owner}: {self.balance}" }
}
fn main() {
    let a = Account(owner: "ann", balance: 100)
    a.deposit(50)
    print(a.withdraw(500))
    print(a.withdraw(30))
    print(a.report())
}
