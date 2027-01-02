package creations;

import java.util.List;

public class Makers {
    public static class Checked<X extends Exception> {
        public final List<X> thrown;

        public Checked(List<X> thrown) throws X {
            this.thrown = thrown;
            if (!thrown.isEmpty()) {
                throw thrown.get(0);
            }
        }
    }

    public static class Choice<T> {
        public final String chosen;

        public Choice(List<T> values) {
            chosen = "list";
        }

        public Choice(Object value) {
            chosen = "object";
        }
    }

    public static class Row<T> {
        public final T[] cells;

        public Row(T... cells) {
            this.cells = cells;
        }
    }

    public class Inner<T> {
        private final T value;

        public Inner(T value) {
            this.value = value;
        }

        public T get() {
            return value;
        }
    }
}
