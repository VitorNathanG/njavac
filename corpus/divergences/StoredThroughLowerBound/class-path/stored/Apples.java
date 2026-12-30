package stored;

import java.util.function.Supplier;

public class Apples<T extends Apple> extends Box<T> {
    static <T extends Apple> Apples<T> like(Apples<T> other) {
        return new Apples<>();
    }

    Apples<T> load(Supplier<? extends T[]> some) {
        array = some.get();
        return this;
    }
}
