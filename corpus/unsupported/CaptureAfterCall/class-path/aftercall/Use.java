package aftercall;

public class Use<S> {
    public static class Num<T extends Number> { }

    public Num<? super S> num;

    public static Use<String> ofText() {
        return new Use<>();
    }

    public static String plain(Number value) {
        return "Number";
    }

    public static String plain(Object value) {
        return "Object";
    }

    public static String first(Object first, Object second) {
        return (String) first;
    }
}
