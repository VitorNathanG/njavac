package base;

public interface Open extends Hidden {
    static String label(Open value) {
        return "[" + value.name() + "]";
    }
}
