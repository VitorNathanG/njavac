package tables;

public class ItemTable<T> {
    public static ItemTable<? extends Integer> integers = new ItemTable<>(new Integer[] {1, 2});

    public static ItemTable<? super Integer> numbers = new ItemTable<>(new Number[] {1.5, 2});

    public static ItemTable<? extends CharSequence> texts =
            new ItemTable<>(new CharSequence[] {"a", "b"});

    /** The elements are in an array of objects. */
    public static ItemTable<? extends Integer> open = ItemTable.<Integer>empty(2);

    private static int uses;

    public T[] items;

    public T[][] rows;

    private ItemTable(T[] items) {
        this.items = items;
    }

    @SuppressWarnings("unchecked")
    private static <U> ItemTable<U> empty(int length) {
        return new ItemTable<>((U[]) new Object[length]);
    }

    static {
        Number[][] rows = {{1, 2.5}, {3}};
        ItemTable<Number> table = new ItemTable<>(rows[0]);
        table.rows = rows;
        numbers = table;
    }

    public T[] array() {
        uses++;
        return items;
    }

    public static int uses() {
        return uses;
    }
}
