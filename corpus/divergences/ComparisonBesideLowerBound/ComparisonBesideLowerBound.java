import above.Box;

public class ComparisonBesideLowerBound {
    public static void main(String[] args) {
        // Only the upper bound of a wildcard is compared with `String`.
        System.out.println(Box.aboveInteger() == Box.strings()); // javac: error
    }
}
