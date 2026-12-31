package held;

/** A type parameter whose bound is another one. */
public class Near<A, T extends A> {
    public T value;

    public T get() {
        return value;
    }

    @SafeVarargs
    public final T[] all(T... items) {
        return items;
    }

    public static Near<Integer, ? extends Number> integers() {
        return new Near<Integer, Integer>();
    }

    public static Near<Integer, ? extends Comparable<Integer>> comparables() {
        return new Near<Integer, Integer>();
    }

    public static Near<Number[], ? extends Integer[]> numbers() {
        Near<Number[], Integer[]> near = new Near<>();
        near.value = new Integer[] {7, 8};
        return near;
    }

    public static Near<Object[], ?> objects() {
        Near<Object[], String[]> near = new Near<>();
        near.value = new String[] {"object"};
        return near;
    }
}
