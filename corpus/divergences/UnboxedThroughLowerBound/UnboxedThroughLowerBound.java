import unboxed.Source;

public class UnboxedThroughLowerBound {
    public static void main(String[] args) {
        // The value is a subtype of `Integer` here, so it cannot be cast to `Long`.
        System.out.println((long) Source.NUMBERS.pair().first()); // javac: error
        System.out.println((double) Source.NUMBERS.pair().first());
        System.out.println((int) Source.NUMBERS.pair().first());
    }
}
