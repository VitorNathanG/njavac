package rawbound;

import java.util.List;

public class Sorter<T extends Comparable> {
    private final T[] values;

    private Sorter(T[] values) {
        this.values = values;
    }

    public static Sorter<? extends String> ofText() {
        return new Sorter<String>(new String[] {"a"});
    }

    public static Sorter<? super String> aboveText() {
        return new Sorter<String>(new String[] {"a"});
    }

    public String pick(Comparable<Integer> value) {
        return "Comparable<Integer>";
    }

    public String pick(Object value) {
        return "Object";
    }

    public T first() {
        return values[0];
    }

    public T[] all() {
        return values;
    }

    public static String over(Comparable<Integer> value) {
        return "Comparable<Integer>";
    }

    public static String over(Object value) {
        return "Object";
    }

    public static String arrays(Comparable<Integer>[] values) {
        return "Comparable<Integer>[]";
    }

    public static String arrays(Object values) {
        return "Object";
    }
}
