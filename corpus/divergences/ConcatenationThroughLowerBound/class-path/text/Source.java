package text;

import java.util.function.Supplier;

/** Gives an object to a {@code Num} and a {@code Word} without an unchecked conversion. */
public class Source<S> {
    public static final Source<String> TEXT = new Source<>(() -> "text");
    public static final Source<Integer> FIVE = new Source<>(() -> 5);

    private final Num<? super S> num;
    private final Word<? super S> word;

    private Source(Supplier<S> source) {
        Num<? super S> none = null;
        num = Num.like(none).load(source);
        Word<? super S> empty = null;
        word = Word.like(empty).load(source);
    }

    public Num<? super S> num() {
        return num;
    }

    public Word<? super S> word() {
        return word;
    }
}
