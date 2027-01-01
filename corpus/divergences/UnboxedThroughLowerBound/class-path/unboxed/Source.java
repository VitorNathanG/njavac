package unboxed;

public class Source<S> {
    public static final Source<Comparable<Integer>> NUMBERS = new Source<>();

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Pair<? extends S, ? super S> pair() {
        return new Pair();
    }
}
