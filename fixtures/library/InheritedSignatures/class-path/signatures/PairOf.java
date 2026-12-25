package signatures;

public abstract class PairOf<A, B> {
    public String join(A first, B second) {
        return "concrete " + first + second;
    }

    public abstract String join(Object first, String second);
}
