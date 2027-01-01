package rawbound;

public class Bounded<T extends Comparable<?>> {
    public static Comparable<Integer> integer;

    public T value;

    public static Bounded<?> ofUnknown() {
        Bounded<Integer> bounded = new Bounded<>();
        bounded.value = 5;
        return bounded;
    }
}
