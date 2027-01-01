package literals;

import java.util.List;

public class Kinds {
    public static Class<String> text;
    public static Class<Integer> integer;
    public static Class<Void> nothing;
    public static Class<List> list;
    public static Class<int[]> array;
    public static Class<? extends Number> number;
    public static Class<? super Integer> above;

    public static String text(Class<String> type) {
        return "text " + type.getName();
    }

    public static String text(Object value) {
        return "object " + value;
    }

    public static String number(Class<? extends Number> type) {
        return "number " + type.getName();
    }

    public static String number(Object value) {
        return "object " + value;
    }

    public static String show(String value) {
        return "string " + value;
    }

    public static String show(Integer value) {
        return "integer " + value;
    }

    public static String show(Object value) {
        return "object " + value;
    }
}
