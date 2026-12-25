package capture;

public class Numbers<T extends Number> {
    @SafeVarargs
    public final String all(T... items) {
        return items.getClass().getSimpleName() + " " + items.length;
    }
}
