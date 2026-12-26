package declared;

public class Tasks<T extends Runnable> {
    public T item;

    @SuppressWarnings("unchecked")
    public T[] items = (T[]) new Runnable[1];

    public void all(Runnable... items) {
        System.out.println("tasks " + items.length);
    }
}
