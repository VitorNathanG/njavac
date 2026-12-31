package stored;

import java.util.function.Supplier;

public class Source<S> {
    /** Its array has the class `Pear[]`. */
    public static final Source<Pear> ANY = new Source<>(() -> new Pear[1]);

    public final Apples<? super S> apples;
    public final Mixed<? super S> mixed;

    private Source(Supplier<S[]> some) {
        Apples<? super S> noApples = null;
        apples = Apples.like(noApples).load(some);
        Mixed<? super S> noMixed = null;
        mixed = Mixed.like(noMixed).itself();
    }
}
