package outside;

public class TextTask<T extends CharSequence & Runnable> {
    public void set(T item) {
        System.out.println("set");
    }
}
