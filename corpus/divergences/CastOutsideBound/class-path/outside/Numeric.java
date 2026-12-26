package outside;

public class Numeric<T extends Number> {
    public T value;

    public T[] values;

    @SuppressWarnings("unchecked")
    public T[] elements() {
        return (T[]) new Number[1];
    }

    public void set(T item) {
        System.out.println("set");
    }

    public void second(int number, T item) {
        System.out.println("second");
    }

    public void array(T[] items) {
        System.out.println("array");
    }
}
