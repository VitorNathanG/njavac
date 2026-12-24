import java.io.Serializable;

public class InnerClassCreation {
    final String name;

    InnerClassCreation(String name) {
        this.name = name;
    }

    static InnerClassCreation outer(String name) {
        System.out.println("outer " + name);
        return name == null ? null : new InnerClassCreation(name);
    }

    static int argument(int x) {
        System.out.println("argument " + x);
        return x;
    }

    class Inner {
        final int value;

        Inner(int value) {
            this.value = value;
            System.out.println("inner of " + name + " " + value);
            show();
        }

        Inner() {
            this(name.length());
        }

        void show() {
            System.out.println("inner shows " + name);
        }
    }

    // The superclass constructor calls a method that needs both enclosing instances.
    class Overriding extends Inner {
        int later = 6;

        Overriding(InnerClassCreation other) {
            other.super(other.name.length());
        }

        Overriding() {
        }

        void show() {
            System.out.println("overriding shows " + name + " " + later);
        }
    }

    class Implicit extends Inner {
    }

    static class Outside extends Inner {
        Outside(InnerClassCreation outer, int x) {
            outer(outer == null ? null : outer.name + "!").super(argument(x));
        }
    }

    private class Hidden {
        long a;
        double b;
        int c;

        Hidden(long a, double b, int c) {
            this.a = a;
            this.b = b;
            this.c = c + name.length();
        }

        Hidden(long a) {
            this(a, a / 2.0, 3);
        }

        public String toString() {
            return a + " " + b + " " + c;
        }
    }

    class Heir extends InnerClassCreation {
        Heir() {
            super("heir of " + InnerClassCreation.this.name);
        }

        void create() {
            new Inner(1);
            InnerClassCreation.this.new Inner(2);
            System.out.println(InnerClassCreation.this.new Hidden(8L));
        }
    }

    class Stored implements Serializable {
    }

    static void failing(int kind) {
        try {
            if (kind == 0) {
                outer(null).new Inner(argument(1));
            } else if (kind == 1) {
                new Outside(null, 2);
            } else {
                InnerClassCreation none = null;
                none.new Stored();
            }
            System.out.println("no exception");
        } catch (NullPointerException e) {
            System.out.println("null " + e.getMessage());
        }
    }

    public static void main(String[] args) {
        System.out.println(outer("one").new Inner(argument(4)).value);
        InnerClassCreation two = new InnerClassCreation("two");
        System.out.println(two.new Inner().value);
        System.out.println(two.new Overriding(outer("three")).value);
        System.out.println(two.new Overriding().later);
        System.out.println(two.new Implicit().value);
        System.out.println(new Outside(two, 11).value);
        two.new Heir().create();
        failing(0);
        failing(1);
        failing(2);
        InnerClassCreation four;
        (four = outer("four")).new Inner(four.name.length());
    }
}
