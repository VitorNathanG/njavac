package slots;

public class Crate<T> {
    public T value;

    public static Crate<? super Integer> consumer() {
        return new Crate<Number>();
    }

    public static Crate<? extends Number> producer() {
        return new Crate<Integer>();
    }
}
