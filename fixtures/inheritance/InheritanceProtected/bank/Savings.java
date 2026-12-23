package bank;

public class Savings extends Account {
    public static int rate = 4;

    Savings(Account other) {
        super(other.balance, other.owner + "'s savings");
    }

    int secret() {
        return super.secret() + 20;
    }

    public Integer number() {
        return null;
    }
}
