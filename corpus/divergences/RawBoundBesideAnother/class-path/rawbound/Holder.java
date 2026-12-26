package rawbound;

public class Holder<T extends Comparable<?>> {
    private final T value;

    private Holder(T value) {
        this.value = value;
    }

    public static Holder<?> ofUnknown() {
        return new Holder<String>("a");
    }

    public static Holder<? super String> aboveText() {
        return new Holder<String>("a");
    }

    public T first() {
        return value;
    }

    public String pick(Comparable<Integer> value) {
        return "Comparable<Integer>";
    }

    public String pick(Object value) {
        return "Object";
    }
}
