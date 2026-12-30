package called;

public class Box<T> {
    protected T value;
    protected T[] array;

    public T get() {
        return value;
    }

    public T[] array() {
        return array;
    }
}
