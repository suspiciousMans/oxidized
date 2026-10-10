struct Account {
    balance: Int,
    fees: Int,
}

impl Account {
    fn deposit(self, amount: Int) {
        self.balance += amount
    }

    fn charge(self, fee: Int) {
        self.balance -= fee
        self.fees += fee
    }
}

fn main() {
    let total = 0
    let product = 1
    for i in range(1, 6) {
        total += i
        product *= i
    }
    print(total)
    print(product)

    let n = 100
    n /= 7
    print(n)
    n %= 5
    print(n)
    n -= -3
    print(n)

    let scale = 2
    scale *= 3 + 4
    print(scale)

    let ratio = 1.5
    ratio *= 4.0
    ratio -= 0.5
    print(ratio)

    let word = "ox"
    word += "id"
    word += "ized"
    print(word)

    let acct = Account(balance: 50, fees: 0)
    acct.deposit(25)
    acct.charge(5)
    acct.fees += 1
    print(acct.balance)
    print(acct.fees)
}
