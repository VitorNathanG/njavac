import java.util.ArrayList;
import java.util.LinkedList;

public class ConditionalIntersections {
    interface Named {
        String name();
    }

    interface Sized {
    }

    static class Shape {
        int area(Object other) {
            return 1;
        }

        int area(Shape other) {
            return 2;
        }

        public boolean equals(Shape other) {
            return true;
        }

        public int hashCode() {
            return 42;
        }

        public String toString() {
            return "shape";
        }
    }

    static class Square extends Shape implements Named, Sized {
        public String name() {
            return "square";
        }
    }

    static class Circle extends Shape implements Named, Sized {
        public String name() {
            return "circle";
        }

        int area(Shape other) {
            return 3;
        }
    }

    static class Line implements Named, Sized {
        public String name() {
            return "line";
        }
    }

    static class Broken extends RuntimeException implements Named {
        public String name() {
            return "broken";
        }
    }

    static class Lost extends RuntimeException implements Named {
        public String name() {
            return "lost";
        }
    }

    static void take(Shape shape) {
        System.out.println("shape " + shape);
    }

    static void take(Object object) {
        System.out.println("object");
    }

    static void elements(boolean first) {
        Integer[] numbers = {1, 2};
        String[] texts = {"a", "b"};
        try {
            (first ? numbers : texts)[0] = 5;
            System.out.println("stored " + numbers[0]);
        } catch (ArrayStoreException e) {
            System.out.println("not stored " + texts[0]);
        }
        try {
            (first ? numbers : texts)[1] += "x";
            System.out.println("appended " + texts[1]);
        } catch (ArrayStoreException e) {
            System.out.println("not appended " + numbers[1]);
        }
        System.out.println((first ? numbers : texts).length);
        System.out.println((first ? numbers : texts).clone()[1]);
    }

    static void arrays(boolean first, Square[] squares, Circle[] circles) {
        System.out.println((first ? squares : circles)[0].area(squares[0]));
        Named[] named = (Named[]) (first ? squares : circles);
        System.out.println(named[0].name());
        Shape shape = (first ? squares : circles)[0];
        System.out.println(shape);
    }

    static void failures(boolean first, boolean second) {
        try {
            throw first ? new Broken() : second ? new Lost() : new Broken();
        } catch (Lost e) {
            System.out.println("caught " + e.name());
        } catch (RuntimeException e) {
            System.out.println("other " + ((Named) e).name());
        }
    }

    static void values(boolean first) {
        Square square = new Square();
        Circle circle = new Circle();
        Line line = new Line();
        System.out.println("" + (first ? square : circle));
        System.out.println((first ? square : circle).hashCode());
        System.out.println((first ? square : circle).area(square));
        System.out.println((first ? square : circle).area("x"));
        System.out.println((first ? square : circle).equals(circle));
        take(first ? square : circle);
        Named named = (Named) (first ? square : first ? line : circle);
        System.out.println(named.name());
        System.out.println((first ? square : circle) instanceof Circle);
        System.out.println((first ? square : circle) == square);
        System.out.println((first ? square : circle) == (first ? circle : line));
        System.out.println("" + (first ? "a" : 1));
        System.out.println("" + (first ? "a" : new int[0]).equals("a"));
        System.out.println(Integer.valueOf(1) == (first ? "a" : 1));
        synchronized (first ? square : line) {
            System.out.println("held");
        }
        try {
            System.out.println((int) (first ? 7 : "a"));
        } catch (ClassCastException e) {
            System.out.println("no number");
        }
        System.out.println("" + (first ? new ArrayList() : new LinkedList()));
    }

    public static void main(String[] args) {
        for (int turn = 0; turn < 2; turn++) {
            boolean first = turn == 0;
            values(first);
            elements(first);
            arrays(first, new Square[] {new Square()}, new Circle[] {new Circle()});
            failures(first, !first);
        }
    }
}
