package slots;

public class Counter<T extends Integer> extends Slot<T> {
    private static int uses;

    public T count;

    private Counter(T value) {
        super(value);
        count = value;
    }

    public static Counter<? super Integer> shared = new Counter<Integer>(5);

    public static Counter<? super Integer> next() {
        uses++;
        return shared;
    }

    public static Counter<? super Integer> missing() {
        return null;
    }

    public static int uses() {
        return uses;
    }
}
