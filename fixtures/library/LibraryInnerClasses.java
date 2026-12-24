import java.util.concurrent.locks.AbstractQueuedSynchronizer;

public class LibraryInnerClasses extends AbstractQueuedSynchronizer {
    int held = 1;

    protected boolean isHeldExclusively() {
        return held > 0;
    }

    class Named extends ConditionObject {
        final String name;

        Named(String name) {
            this.name = name;
        }

        String text() {
            return name + " " + held + " " + owns(this);
        }
    }

    static class Outside extends AbstractQueuedSynchronizer.ConditionObject {
        Outside(LibraryInnerClasses outer) {
            outer.super();
        }
    }

    static LibraryInnerClasses none() {
        System.out.println("none");
        return null;
    }

    public static void main(String[] args) {
        LibraryInnerClasses first = new LibraryInnerClasses();
        LibraryInnerClasses second = new LibraryInnerClasses();
        ConditionObject condition = first.new ConditionObject();
        System.out.println(first.owns(condition) + " " + second.owns(condition));
        System.out.println(first.hasWaiters(condition));
        System.out.println(second.new Named("named").text());
        System.out.println(first.owns(new Outside(first)) + " " + second.owns(new Outside(first)));
        AbstractQueuedSynchronizer plain = first;
        Object body = plain.new ConditionObject() {
            public String toString() {
                return "body " + first.owns(this) + " " + second.owns(this);
            }
        };
        System.out.println(body);
        try {
            none().new ConditionObject();
        } catch (NullPointerException e) {
            System.out.println("no condition");
        }
    }
}
