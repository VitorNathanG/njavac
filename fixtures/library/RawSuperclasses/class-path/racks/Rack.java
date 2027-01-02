package racks;

import java.io.IOException;
import java.util.List;

/** A generic class with members of its own type parameter. */
public abstract class Rack<T extends Number> {
    public T top;
    protected List<T> rest;
    public static int count;

    protected Rack(T top, List<T> rest) throws IOException {
        if (top == null) {
            throw new IOException("empty");
        }
        this.top = top;
        this.rest = rest;
        count++;
    }

    public static String label(Object value) {
        return "rack of " + value;
    }

    /** Called with `top`, and with the value of a shelf. */
    protected abstract T next(T value);

    public <E extends T> E pass(E value) {
        return value;
    }

    public final T run() {
        top = next(top);
        return top;
    }

    public class Shelf {
        public T held = top;

        public Shelf(int times) {
            for (int i = 0; i < times; i++) {
                held = next(held);
            }
        }

        public T held() {
            return held;
        }

        public static String name() {
            return "shelf";
        }
    }

    public class Box<S> {
        public final S content;

        public Box(S content) {
            this.content = content;
        }

        public T owner() {
            return top;
        }
    }
}
