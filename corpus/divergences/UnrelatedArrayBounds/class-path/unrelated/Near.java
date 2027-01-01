package unrelated;

public class Near<A, T extends A> {
    public static Near<Number[], ? extends Comparable<?>[]> numbers() {
        return new Near<Number[], Integer[]>();
    }

    public T get() {
        return null;
    }
}
