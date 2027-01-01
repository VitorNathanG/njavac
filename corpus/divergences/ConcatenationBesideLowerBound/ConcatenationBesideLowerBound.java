import bounds.Fields;

public class ConcatenationBesideLowerBound {
    public static void main(String[] args) {
        // Only the upper bound of the wildcard is compared with `String`.
        Fields.above += "b"; // javac: error
        System.out.println(Fields.above);
    }
}
