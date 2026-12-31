package uses;

import java.util.function.Supplier;

public class Source<S> {
    public static Source<Mark> any;
    public static Source<Integer> five;

    public final Whole<? super S> whole;

    private Source(Supplier<S[]> some, Supplier<S[][]> all) {
        Whole<? super S> none = null;
        whole = Whole.like(none).load(some, all);
    }

    /** Gives `any` a new `Mark[]` and a new `Mark[][]`, and `five` arrays of its class. */
    public static void load() {
        Mark[] marks = {new Mark("first"), new Mark("second")};
        Mark[][] rows = {{new Mark("row")}};
        any = new Source<>(() -> marks, () -> rows);
        five = new Source<>(() -> new Integer[] {5}, () -> new Integer[1][1]);
    }
}
