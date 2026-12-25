package slots;

public class Limited<T extends Number> extends Slot<T> {
    public T limit;

    private Limited(T value) {
        super(value);
        limit = value;
    }

    public static Limited<? super Integer> shared = new Limited<Number>(1.5);
}
