package rawsuper;

import java.util.ArrayList;
import java.util.List;

/** Classes with a raw superclass, and methods that take a list. */
@SuppressWarnings({"rawtypes", "unchecked"})
public class Values {
    public static class Mid<T> extends ArrayList { }

    public static class Below extends Mid<Integer> { }

    public static class Raws extends ArrayList { }

    public static class Typed<T> extends Raws { }

    public static class BelowRaws extends Typed<Integer> { }

    /** A `BelowRaws` is a subtype of the type parameter of a `Bounded<? super BelowRaws>`. */
    public static class Bounded<T extends Raws> {
        public String over(List<String> values) {
            return "List<String>";
        }

        public String over(Object value) {
            return "Object";
        }
    }

    public static Bounded<? super BelowRaws> bounded() {
        return new Bounded<>();
    }

    public static class Direct extends Mid<Integer> implements List { }

    public static Mid<Integer> mid() {
        return new Mid<>();
    }

    public static String over(List<String> values) {
        return "List<String>";
    }

    public static String over(Object value) {
        return "Object";
    }

    public static String any(List<?> values) {
        return "List<?>";
    }

    public static String any(Object value) {
        return "Object";
    }

    public static String arrays(List<String>[] values) {
        return "List<String>[]";
    }

    public static String arrays(Object value) {
        return "Object";
    }

    public static Mid<Integer>[] array() {
        return new Mid[0];
    }
}
