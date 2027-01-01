package unboxed;

public class Pair<A, B extends Integer> {
    @SuppressWarnings("unchecked")
    public A first() {
        return (A) (Object) 5;
    }
}
