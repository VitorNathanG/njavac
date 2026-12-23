import bank.Account;
import bank.Holder;
import static bank.Savings.rate;

public class InheritanceProtected {
    public static void main(String[] args) {
        Child child = new Child(100);
        System.out.println(child.work(child, new GrandChild()));
        System.out.println(child.total() + " " + Account.sum(child) + " " + rate + Child.sum(child));
        Holder holder = new Holder(child);
        System.out.println(holder.show() + holder.savings.title() + new GrandChild().title());
        System.out.println(holder.savings.close() + child.close(1));
        System.out.println(Holder.fail(child));
    }
}

class Child extends Account {
    int near = 50;

    Child(int start) {
        super(start, "child");
    }

    // Has no access to the method of the superclass, and so does not override it.
    int secret() {
        return 1000;
    }

    protected int fee() {
        return super.fee() + 1;
    }

    int close(int by) {
        return by + close();
    }

    String work(Child other, GrandChild last) {
        balance += 5;
        this.balance -= 1;
        super.balance *= 2;
        other.balance++;
        last.balance = near;
        used = used + 1;
        Account.used += 10;
        return balance + owner + other.fee() + last.fee() + secret() + count() + Account.count()
            + super.count();
    }

    int total() {
        return used + fee();
    }
}

class GrandChild extends Child {
    GrandChild() {
        super(7);
    }

    public int fee() {
        return super.fee() * 2;
    }

    public String title() {
        return "grand " + super.title();
    }
}
