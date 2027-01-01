package values;

import java.util.List;

public class Values<T extends Number> {
    public static Class<? extends Number> number;
    public static Class<? extends CharSequence> characters;
    public static Class<?> any;
    public static List<String> names = List.of("name");

    private final T value;

    public Values(T value) {
        this.value = value;
    }

    public static Values<?> some() {
        return new Values<>(5);
    }

    public T get() {
        return value;
    }

    public static String kind(Class<? extends Number> type) {
        return "number " + type.getSimpleName();
    }

    public static String kind(Object value) {
        return "object " + value;
    }

    public static String array(Class<? extends Number[]> type) {
        return "numbers " + type.getSimpleName();
    }

    public static String array(Object value) {
        return "object " + value;
    }

    public static String show(Integer value) {
        return "integer " + value;
    }

    public static String show(Object value) {
        return "object " + value;
    }
}
