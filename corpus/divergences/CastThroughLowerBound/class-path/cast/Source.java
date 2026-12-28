package cast;

public class Source<S> {
    public static final Source<Object> ANY = new Source<>();
    public static final Source<String> TEXT = new Source<>();

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Num<? super S> num() {
        return new Num();
    }
}
