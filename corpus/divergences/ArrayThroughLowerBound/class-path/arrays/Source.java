package arrays;

import java.util.function.Supplier;

/** Gives an array to a {@code Num} and a {@code Whole} without an unchecked conversion. */
public class Source<S> {
    public static final Source<String> TEXT = new Source<>(() -> new String[] {"text"});
    public static final Source<Object> FIVE = new Source<>(() -> new Object[] {5});
    public static final Source<Object> MIXED = new Source<>(() -> new Object[] {5, "mixed"});

    private final Num<? super S> num;
    private final Whole<? super S> whole;

    private Source(Supplier<S[]> items) {
        Num<? super S> none = null;
        num = Num.like(none).load(items);
        Whole<? super S> empty = null;
        whole = Whole.like(empty).load(items);
    }

    public Num<? super S> num() {
        return num;
    }

    public Whole<? super S> whole() {
        return whole;
    }
}
