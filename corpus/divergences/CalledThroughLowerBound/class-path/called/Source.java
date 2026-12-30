package called;

import java.util.function.Supplier;

/** Gives a {@code String} to a {@code Num} and a {@code Whole} without an unchecked conversion. */
public class Source<S> {
    public static final Source<String> TEXT =
            new Source<>(() -> "text", () -> new String[] {"text"});

    private final Num<? super S> num;
    private final Whole<? super S> whole;

    private Source(Supplier<S> value, Supplier<S[]> array) {
        Num<? super S> none = null;
        num = Num.like(none).load(value, array);
        Whole<? super S> empty = null;
        whole = Whole.like(empty).load(value);
    }

    public Num<? super S> num() {
        return num;
    }

    public Whole<? super S> whole() {
        return whole;
    }
}
