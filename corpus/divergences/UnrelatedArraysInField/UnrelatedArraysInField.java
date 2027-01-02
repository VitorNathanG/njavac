import nearbounds.Near;

/** The bounds of the captured type are arrays, and neither is a subtype of the other. */
public class UnrelatedArraysInField {
    static Near<Number[], ? extends Comparable<?>[]> field; // error: NJS0001

    public static void main(String[] args) {
        System.out.println(field);
    }
}
