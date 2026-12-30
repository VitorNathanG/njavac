package stored;

import java.util.function.Supplier;

public class Source<S> {
    /** Its arrays have the class `Object[]`. */
    public static final Source<Object> ANY = new Source<>(() -> new Object[1]);

    public final Apples<? super S> apples;
    public final Mixed<? super S> mixed;

    private Source(Supplier<S[]> some) {
        Apples<? super S> noApples = null;
        apples = Apples.like(noApples).load(some);
        Mixed<? super S> noMixed = null;
        mixed = Mixed.like(noMixed).itself();
    }
}
