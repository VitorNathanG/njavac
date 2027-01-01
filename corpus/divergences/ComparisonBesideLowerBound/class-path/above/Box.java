package above;

@SuppressWarnings({"unchecked", "rawtypes"})
public class Box<T> {
    private static final Box ONE = new Box();

    public static Box<? super Integer> aboveInteger() {
        return ONE;
    }

    public static Box<String> strings() {
        return ONE;
    }
}
