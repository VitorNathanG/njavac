package bounds;

/** A shelf whose type parameter is in its own bound. */
public class Shelf<T extends Comparable<T>> {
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
        return items.getClass().getSimpleName();
    }

    public static Shelf<? extends Integer> integers() {
        Shelf<Integer> shelf = new Shelf<>();
        shelf.value = 5;
        shelf.values = new Integer[] {1, 2, 3};
        return shelf;
    }

    public static Shelf<? extends String> texts() {
        Shelf<String> shelf = new Shelf<>();
        shelf.value = "text";
        return shelf;
    }

    public static Shelf<?> any() {
        return texts();
    }

    public static boolean isBelow(Comparable<? super Integer> value, int limit) {
        return value.compareTo(limit) < 0;
    }
}
