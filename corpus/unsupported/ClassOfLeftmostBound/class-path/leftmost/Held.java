package leftmost;

public class Held<T extends Comparable<T>> {
    private final T value;

    private Held(T value) {
        this.value = value;
    }

    public static Held<? extends Runnable> task() {
        return new Held<Task>(new Task());
    }

    public T get() {
        return value;
    }

    public static String kind(Class<? extends Runnable> type) {
        return "Runnable";
    }

    public static String kind(Object value) {
        return "Object";
    }

    static final class Task implements Runnable, Comparable<Task> {
        public void run() {}

        public int compareTo(Task other) {
            return 0;
        }
    }
}
