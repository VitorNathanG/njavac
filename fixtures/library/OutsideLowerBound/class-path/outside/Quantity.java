package outside;

public class Quantity<T extends Number> {
    public T value;

    public void set(T item) {
        System.out.println("set " + item);
    }

    public void add(Number item) {
        System.out.println("number " + item);
    }

    public void add(Object item) {
        System.out.println("object " + item);
    }

    @SafeVarargs
    public final void all(T... items) {
        System.out.println(items.getClass().getSimpleName() + " " + items.length);
    }

    @SuppressWarnings("unchecked")
    public T[] array() {
        return (T[]) new Number[1];
    }
}
