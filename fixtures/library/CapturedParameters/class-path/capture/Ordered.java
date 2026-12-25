package capture;

public class Ordered<T extends Comparable<T>> {
    public T last;

    public Ordered(T last) {
        this.last = last;
    }

    public T get() {
        return last;
    }

    public String put(T item) {
        return "T " + item;
    }

    public String put(Object item) {
        return "Object " + item;
    }
}
