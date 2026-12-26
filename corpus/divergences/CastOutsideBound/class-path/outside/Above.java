package outside;

public class Above<S> {
    public static Above<String> text() {
        return new Above<>();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Numeric<? super S> numeric() {
        return new Numeric();
    }
}
