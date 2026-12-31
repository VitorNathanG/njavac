package members;

import java.io.IOException;

public class Items {
    public static class Hold<T> {
        private final T item;

        Hold(T item) {
            this.item = item;
        }

        public T get() {
            return item;
        }
    }

    public static class NumberHold<T extends Number> extends Hold<T> {
        NumberHold(T item) {
            super(item);
        }
    }

    public static class FirstHold<T extends First<Integer>> extends Hold<T> {
        public final T value;

        FirstHold(T item) {
            super(item);
            value = item;
        }
    }

    public static class First<A> {
        public A first;

        public A first() {
            return first;
        }

        public String name(Object value) {
            return "class " + value;
        }

        public String twice(Number value) {
            return "" + value + value;
        }
    }

    public interface Second<A> {
        A second();

        default void sink(A value) {
            System.out.println(value);
        }
    }

    public interface Named<T extends Number> {
        default String name(T value) {
            return "interface " + value;
        }

        Object twice(T value);
    }

    public interface Failing<X extends Exception> {
        void fail() throws X;
    }

    static class Item extends First<Integer>
            implements Second<String>, Named<Number>, Failing<IOException> {
        Item() {
            first = 41;
        }

        public String second() {
            return "second";
        }

        public void fail() throws IOException {
            throw new IOException("failed");
        }
    }

    /** It does not implement `Second`, so that only `null` has both types. */
    public static final class Closed {
        public int size = 3;

        public int twice() {
            return 2 * size;
        }
    }

    public static class ClosedHold<T extends Closed & Second<String>> extends Hold<T> {
        ClosedHold(T item) {
            super(item);
        }
    }

    /** An unchecked cast gives the value the class of the first bound. */
    @SuppressWarnings("unchecked")
    private static <T extends Closed & Second<String>> ClosedHold<T> closedOf(Object item) {
        return new ClosedHold<T>((T) item);
    }

    public static ClosedHold<?> closed() {
        return closedOf(new Closed());
    }

    public static ClosedHold<?> none() {
        return closedOf(null);
    }

    public static NumberHold<? extends Comparable<Integer>> comparable() {
        return new NumberHold<Integer>(7);
    }

    public static FirstHold<? extends Second<String>> texts() {
        return new FirstHold<Item>(new Item());
    }

    public static FirstHold<? extends Second<? extends CharSequence>> wild() {
        return new FirstHold<Item>(new Item());
    }

    public static FirstHold<? extends Named<? super Integer>> above() {
        return new FirstHold<Item>(new Item());
    }

    public static FirstHold<? extends Failing<IOException>> failing() {
        return new FirstHold<Item>(new Item());
    }
}
