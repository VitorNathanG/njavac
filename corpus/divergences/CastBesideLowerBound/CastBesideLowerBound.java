import beside.Source;
import beside.TextLists;

public class CastBesideLowerBound {
    public static void main(String[] args) {
        // Only the upper bound of a wildcard is compared with `Integer`.
        System.out.println((Integer) Source.aboveNumber()); // javac: error
        System.out.println((int) Source.aboveNumber());
        // The type arguments of the bound `List<Integer>` are not compared.
        System.out.println((TextLists) Source.lists() != null);
        // The type argument `Integer` is compared with the upper bound `Object`.
        System.out.println((Comparable<Integer>) Source.aboveNumber());
    }
}
