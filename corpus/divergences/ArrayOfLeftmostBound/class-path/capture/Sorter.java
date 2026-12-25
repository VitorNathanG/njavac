package capture;

public class Sorter<T extends Comparable<T>> {
    public static Sorter<? extends Runnable> of() {
        return new Sorter<Task>();
    }

    @SafeVarargs
    public final String component(T... items) {
        return items.getClass().getComponentType().getName();
    }

    static final class Task implements Runnable, Comparable<Task> {
        public void run() {}

        public int compareTo(Task other) {
            return 0;
        }
    }
}
