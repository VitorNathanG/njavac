package bank;

public class Account extends Base {
    protected static int used;
    protected int balance;
    protected final String owner;
    int near = 3;

    protected Account(int balance, String owner) {
        this.balance = balance;
        this.owner = owner;
    }

    protected int fee() {
        return 2;
    }

    int secret() {
        return 1;
    }

    protected static int count() {
        return used * 100;
    }

    public static int sum(Account account) {
        return account.balance + account.fee() + account.secret() + account.near;
    }
}

class Base {
    public String title() {
        return "title ";
    }

    public int close() {
        return 9;
    }

    public final int last() {
        return 8;
    }
}
