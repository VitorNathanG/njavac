package chains;

import java.util.List;

public class Slot<T> {
    public T value;
    public T[] items;

    public void put(T value) {
        System.out.println("put(T)");
    }

    public void put(Object... values) {
        System.out.println("put(Object...)");
    }

    public void all(List<? extends T> values) {
        System.out.println("all(List)");
    }

    public void all(Object values) {
        System.out.println("all(Object)");
    }

    public Slot<T> self() {
        return this;
    }
}
