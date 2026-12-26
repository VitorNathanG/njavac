import rawbound.Holder;
import rawbound.Sorter;

/** A type variable with the bounds `String` and raw `Comparable` is a subtype of both. */
public class RawBoundBesideAnother {
    public static void main(String[] args) {
        System.out.println(Sorter.over(Sorter.ofText().first()));
        System.out.println(Sorter.arrays(Sorter.ofText().all()));
        // The class `String` has no raw supertype beside `Comparable<String>`.
        System.out.println(Sorter.over("a"));
        // `String` is a subtype of the type variable, and this one of raw `Comparable`. `Double` is
        // no subtype of it.
        System.out.println(Sorter.aboveText().pick("a"));
        System.out.println(Sorter.aboveText().pick(1.5));
        // Raw `Comparable` is a supertype of the bound `Comparable<?>`, too.
        System.out.println(Sorter.over(Holder.ofUnknown().first()));
        System.out.println(Holder.aboveText().pick("a"));
    }
}
