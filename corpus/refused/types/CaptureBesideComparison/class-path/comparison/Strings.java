package comparison;

public class Strings<S> {
    public static class Num<T extends Number> { }

    public Num<? super S> num;

    public static Strings<String> ofText() {
        return new Strings<>();
    }

    public static boolean second(Object first, boolean second) {
        return second;
    }
}
