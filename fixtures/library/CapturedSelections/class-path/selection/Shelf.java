package selection;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

public class Shelf<T> {
    public static Shelf<?> any() {
        return new Shelf<Object>();
    }

    public static Shelf<? extends Number> numbers() {
        return new Shelf<Integer>();
    }

    public static Shelf<? super Integer> integers() {
        return new Shelf<Object>();
    }

    public static Shelf<String> strings() {
        return new Shelf<String>();
    }

    public List<T> items() {
        return new ArrayList<T>();
    }

    public String merge(Collection<T> items) {
        return "Collection";
    }

    public String merge(List<T> items) {
        return "List";
    }

    public String add(Object label, List<T> items) {
        return label + ": List";
    }

    public String add(Object label, Object items) {
        return label + ": Object";
    }
}
