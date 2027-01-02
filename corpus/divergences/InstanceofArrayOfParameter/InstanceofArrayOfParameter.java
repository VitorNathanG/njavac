import rowpairs.Pair;
import rowpairs.RowOf;

public class InstanceofArrayOfParameter {
    static boolean isRow(Pair<? extends Object[], ? extends Number> pair) {
        // Each `RowOf` that is such a `Pair` has a type argument below `Number`.
        return pair instanceof RowOf<? extends Number>; // javac: error
    }

    public static void main(String[] args) {
        System.out.println(isRow(new RowOf<Integer>()));
    }
}
