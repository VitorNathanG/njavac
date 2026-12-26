package outside;

public class Task<T extends Runnable> {
    public T value;

    public void set(T item) {
        System.out.println("set");
    }
}
