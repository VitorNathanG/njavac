package store;

public class Shelf<T> {
    private final T item;

    private Shelf(T item) {
        this.item = item;
    }

    public static Shelf<String> labeled(String label) {
        return new Shelf<>(label);
    }

    public T item() {
        return item;
    }

    public void require(T expected) {
        if (!item.equals(expected)) {
            throw new IllegalStateException(item + " instead of " + expected);
        }
    }
}
