package beside;

import java.io.IOException;

public class Values<S> {
    public interface Runs { }

    public static class Key { }

    public static class Late extends Exception { }

    public interface Own {
        default String over(Object value) {
            return "Own";
        }
    }

    public static class Base {
        public String over(String value) {
            return "Base";
        }
    }

    public static class Num<T extends Number> {
        public String over(Object value) {
            return "over " + value;
        }
    }

    public static class Ints<T extends Integer> { }

    public static class Task<T extends Runs> { }

    public static class Bases<T extends Base> { }

    public static class Lates<T extends Late> { }

    public static class Val<T extends Own> {
        public T value;
    }

    public static class Text {
        public final String name;

        public Text(Runs value) {
            name = "Runs";
        }

        public Text(Object value) {
            name = "Object";
        }
    }

    public interface First {
        String go() throws IOException;
    }

    public interface Second {
        String go() throws Late;
    }

    public interface Both extends First, Second { }

    public final Num<? super S> num = new Num();
    public final Ints<? super S> ints = new Ints();
    public final Task<? super S> task = new Task();
    public final Bases<? super S> bases = new Bases();
    public final Lates<? super S> lates = new Lates();

    public static Values<String> ofText() {
        return new Values<>();
    }

    public static Values<Object> ofObject() {
        return new Values<>();
    }

    public static Values<Key> ofKey() {
        return new Values<>();
    }

    public static Values<Own> ofOwn() {
        return new Values<>();
    }

    public static Values<IOException> ofException() {
        return new Values<>();
    }

    public static Val<?> val() {
        Val<Own> result = new Val<>();
        result.value = new Own() { };
        return result;
    }

    public static Both both() {
        return () -> "Both";
    }

    public static String plain(Number value) {
        return "Number";
    }

    public static String plain(Object value) {
        return "Object";
    }

    public static String pair(Object first, Object second) {
        return name(first) + " " + name(second);
    }

    private static Object name(Object value) {
        return value instanceof String ? value : value.getClass().getSimpleName();
    }
}
