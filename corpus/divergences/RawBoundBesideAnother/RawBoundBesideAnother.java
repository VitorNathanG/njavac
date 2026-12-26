import rawbound.Sorter;

/** A type variable with the bounds `String` and raw `Comparable` is a subtype of both. */
public class RawBoundBesideAnother {
    public static void main(String[] args) {
        System.out.println(Sorter.over(Sorter.ofText().first()));
        System.out.println(Sorter.arrays(Sorter.ofText().all()));
        // The class `String` has no raw supertype beside `Comparable<String>`.
        System.out.println(Sorter.over("a"));
    }
}
