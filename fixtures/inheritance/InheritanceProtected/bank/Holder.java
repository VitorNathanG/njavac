package bank;

public class Holder {
    public final Savings savings;

    public Holder(Account account) {
        savings = new Savings(account);
    }

    public String show() {
        Account account = savings;
        return account.owner + savings.balance + Account.sum(account) + savings.last() + account.used;
    }

    public static int fail(Account account) {
        return ((Savings) account).fee();
    }
}
