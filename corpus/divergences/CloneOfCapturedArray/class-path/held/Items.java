package held;

public class Items<T> {
    private T value;

    public T get() {
        return value;
    }

    public static Items<? extends int[]> integers() {
        Items<int[]> items = new Items<>();
        items.value = new int[] {4, 5};
        return items;
    }
}
