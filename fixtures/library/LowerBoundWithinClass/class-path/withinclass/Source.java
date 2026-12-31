package withinclass;

public class Source<T> {
    private final T value;

    public Source(T value) {
        this.value = value;
    }

    public T get() {
        return value;
    }

    public static Source<? extends Integer> ofInts() {
        return new Source<>(5);
    }
}
