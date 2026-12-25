package capture;

public class Constants<E extends Enum<E>> {
    public String put(E item) {
        return "E " + item;
    }

    public String put(Object item) {
        return "Object " + item;
    }
}
