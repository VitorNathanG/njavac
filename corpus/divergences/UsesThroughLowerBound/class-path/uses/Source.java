package uses;

import java.util.function.Supplier;

public class Source<S> {
    public static Source<Object> any;
    public static Source<Integer> five;

    public final Whole<? super S> whole;

    private Source(Supplier<S[]> some, Supplier<S[][]> all) {
        Whole<? super S> none = null;
        whole = Whole.like(none).load(some, all);
    }

    /** Gives `any` a new `Object[]` and a new `Object[][]`, and `five` arrays of its class. */
    public static void load() {
        Object[] objects = {5, new Mark()};
        Object[][] rows = {{new Mark()}};
        any = new Source<>(() -> objects, () -> rows);
        five = new Source<>(() -> new Integer[] {5}, () -> new Integer[1][1]);
    }
}
