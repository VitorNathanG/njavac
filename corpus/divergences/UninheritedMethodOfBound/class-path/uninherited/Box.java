package uninherited;

public class Box<X> {
    public final X value;

    private Box(X value) {
        this.value = value;
    }

    /** The value has the concrete {@code join(String[])} and not the method of the interface. */
    public static Box<? extends Joiner<String[]>> of() {
        return new Box<>(new Joiner<>());
    }

    public interface Joins {
        default String join(String... values) {
            return "interface";
        }
    }

    public static class Joiner<T> implements Joins {
        public String join(T value) {
            return "one";
        }

        public String join(Object... values) {
            return "objects";
        }
    }
}
