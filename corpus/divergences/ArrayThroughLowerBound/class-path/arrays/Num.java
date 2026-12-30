package arrays;

import java.util.function.Supplier;

public class Num<T extends Number> extends Box<T> {
    static <T extends Number> Num<T> like(Num<T> other) {
        return new Num<>();
    }

    Num<T> load(Supplier<? extends T[]> source) {
        items = source.get();
        return this;
    }
}
