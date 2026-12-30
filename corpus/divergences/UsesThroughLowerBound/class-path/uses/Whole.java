package uses;

import java.util.function.Supplier;

public class Whole<T extends Integer> extends Box<T> {
    static <T extends Integer> Whole<T> like(Whole<T> other) {
        return new Whole<>();
    }

    Whole<T> load(Supplier<? extends T[]> some, Supplier<? extends T[][]> all) {
        array = some.get();
        rows = all.get();
        return this;
    }
}
