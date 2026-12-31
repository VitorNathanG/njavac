package outside;

public class Marked<T extends Object & Runnable> {
    public T value;
    public T[] values;
    public T[][] rows;

    public void set(T item) {
        System.out.println("set " + item);
    }
}
