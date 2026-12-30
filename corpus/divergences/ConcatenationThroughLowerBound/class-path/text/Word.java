package text;

import java.util.function.Supplier;

public class Word<T extends String> extends Box<T> {
    static <T extends String> Word<T> like(Word<T> other) {
        return new Word<>();
    }

    Word<T> load(Supplier<? extends T> source) {
        value = source.get();
        return this;
    }
}
