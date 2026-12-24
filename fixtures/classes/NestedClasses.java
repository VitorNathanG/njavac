import java.util.Date;

public class NestedClasses {
    private static int created;
    private static final int WIDTH = Grid.Cell.SIZE * 2;
    private int balance = 10;

    private NestedClasses(int balance) {
        this.balance += balance;
    }

    private int doubled() {
        return balance * 2;
    }

    private static String label(int value) {
        return "<" + value + ">";
    }

    static class Node {
        private final int value;
        private Node next;

        private Node(int value, Node next) {
            this.value = value;
            this.next = next;
            created++;
        }

        private static Node reversed(Node list) {
            Node result = null;
            for (Node at = list; at != null; at = at.next) {
                result = new Node(at.value, result);
            }
            return result;
        }
    }

    // It uses the private members of the enclosing class and of its other member classes.
    private static class Auditor {
        private String audit(NestedClasses account, Node node) {
            account.balance -= node.value;
            node.next = null;
            return label(account.doubled()) + new NestedClasses(1).balance + created;
        }
    }

    interface Grid {
        int ROWS = 3;

        class Cell implements Grid {
            static final int SIZE = 21;

            public int area() {
                return ROWS * SIZE;
            }
        }

        int area();

        private int hidden() {
            return area() + 1;
        }
    }

    static class Date {
        public String toString() {
            return "own date";
        }
    }

    static class Base {
        private String name = "private in Base";
        String shared = "inherited";

        private String describe() {
            return "Base.describe";
        }
    }

    private static String name = "of the enclosing class";
    static String shared = "hidden by the inherited one";

    private static String describe() {
        return "NestedClasses.describe";
    }

    static class Derived extends Base {
        // A private member of the superclass is not inherited, so the names lead outwards.
        String names() {
            return name + ", " + shared + ", " + describe() + ", " + super.describe() + ", "
                    + super.name;
        }
    }

    static class Text {
        int length = 4;
    }

    static Text Shape = new Text();

    static class User {
        static class Shape {
            static int length = 5;
        }

        // The variable of the enclosing class obscures the nearer class.
        static int length() {
            return Shape.length + new Shape().length;
        }
    }

    static class Overloads {
        private void show(int value) {
            System.out.println("int " + value);
        }

        void show(long value) {
            System.out.println("long " + value);
        }
    }

    static class Failure extends Exception {
        final int code;

        Failure(int code) {
            super("failure " + code);
            this.code = code;
        }
    }

    static class Resource implements AutoCloseable {
        public void close() throws Failure {
            throw new Failure(2);
        }
    }

    static class First {
        static int count = 7;

        static {
            System.out.println("First starts");
        }
    }

    static class Second extends First {
        static int other = 8;

        static {
            System.out.println("Second starts");
        }
    }

    static int width(int value) {
        switch (value) {
            case WIDTH:
                return 1;
            case NestedClasses.Grid.Cell.SIZE:
                return 2;
            default:
                return 3;
        }
    }

    public static void main(String[] args) {
        Node list = null;
        for (int i = 0; i < 4; i++) {
            list = new Node(i, list);
        }
        String digits = "";
        for (Node at = Node.reversed(list); at != null; at = at.next) {
            digits += at.value;
        }
        System.out.println(digits + " " + created);
        NestedClasses account = new NestedClasses(5);
        System.out.println(new Auditor().audit(account, list) + (list.next == null));
        Grid grid = new Grid.Cell();
        System.out.println(grid.area() + " " + grid.hidden() + " " + Grid.Cell.ROWS);
        System.out.println(new Date() + " " + (new java.util.Date() instanceof java.util.Date));
        System.out.println(new Derived().names());
        System.out.println(User.length());
        new Overloads().show(1);
        new Overloads().show(1L);
        try (Resource resource = new Resource()) {
            System.out.println(resource != null);
        } catch (Failure failure) {
            System.out.println(failure.code + " " + failure);
        }
        System.out.println(Second.count);
        System.out.println(Second.other);
        System.out.println(width(42) + " " + width(21) + " " + width(0));
        Node[] nodes = {list, new Node(9, list)};
        Object some = nodes;
        System.out.println(((Node[]) some)[1].next.value + " " + (some instanceof Node[]));
    }
}
