package capture;

public class Sink<T> {
    public String put(T item) {
        return "T " + item;
    }

    public String number(T item) {
        return "T";
    }

    public String number(long item) {
        return "long";
    }

    public String narrow(T item) {
        return "T";
    }

    public String narrow(Number item) {
        return "Number";
    }

    public String array(T[] items) {
        return "T[] " + items.length;
    }

    @SafeVarargs
    public final String all(T... items) {
        return items.getClass().getSimpleName() + " " + items.length;
    }

    @SafeVarargs
    public final String rows(T[]... rows) {
        return rows.getClass().getSimpleName() + " " + rows.length;
    }
}
