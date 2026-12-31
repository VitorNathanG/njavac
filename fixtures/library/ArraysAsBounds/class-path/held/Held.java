package held;

import java.util.List;

/** A holder that has values of its type parameter. */
public class Held<T> {
    public T value;
    public T[] values;

    public T get() {
        return value;
    }

    public void put(T next) {
        value = next;
    }

    @SafeVarargs
    public final String kind(T... items) {
        return items.getClass().getSimpleName() + items.length;
    }

    @SafeVarargs
    private static <E> Held<E> of(E... items) {
        Held<E> held = new Held<>();
        held.value = items[0];
        held.values = items;
        return held;
    }

    public static Held<? extends int[]> integers() {
        return of(new int[] {3, 4, 5}, new int[] {6});
    }

    public static Held<? extends String[]> texts() {
        return of(new String[] {"one", "three"}, new String[0]);
    }

    public static Held<? extends int[][]> grid() {
        return of(new int[][] {{1, 2}, {3}}, new int[0][]);
    }

    @SuppressWarnings("unchecked")
    public static Held<? extends List<String>[]> lists() {
        Held<List<String>[]> held = new Held<>();
        held.value = (List<String>[]) new List<?>[] {List.of("a", "b"), List.of()};
        return held;
    }

    /** The value is a string, and no array. */
    @SuppressWarnings({"unchecked", "rawtypes"})
    public static Held<? extends int[]> wrong() {
        Held held = new Held();
        held.value = "wrong";
        return held;
    }
}
