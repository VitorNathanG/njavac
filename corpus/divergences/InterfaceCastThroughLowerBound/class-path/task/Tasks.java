package task;

public class Tasks<S> {
    public static final Tasks<Object> ANY = new Tasks<>();

    static final Task ONE = new Task();

    public static final Tasks<String> TEXT = new Tasks<>();

    // The lower bound permits the `String`.
    public static void store() {
        TEXT.one().value = "text";
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Task<? super S> one() {
        return ONE;
    }
}
