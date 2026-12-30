package text;

import java.util.function.Supplier;

/** Gives a {@code String} to a {@code Num} without an unchecked conversion. */
public class Source<S> {
    public static final Source<String> TEXT = new Source<>(() -> "text");

    private final Num<? super S> num;

    private Source(Supplier<S> source) {
        Num<? super S> none = null;
        num = Num.like(none).load(source);
    }

    public Num<? super S> num() {
        return num;
    }
}
