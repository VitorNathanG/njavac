package otherarguments;

import java.util.List;

public class Lists {
    @SuppressWarnings("unchecked")
    public static List<Integer>[] ofIntegers() {
        return new List[1];
    }

    public static String over(List<String>[] values) {
        return "List<String>[]";
    }

    public static String over(Object value) {
        return "Object";
    }

    public static String compare(Comparable<String>[] values) {
        return "Comparable<String>[]";
    }

    public static String compare(Object value) {
        return "Object";
    }

    public static String all(List<String>... values) {
        return "List<String>...";
    }

    public static String all(Object value, Object... values) {
        return "Object, Object...";
    }
}
