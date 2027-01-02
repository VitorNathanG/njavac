import twins.Pair;
import twins.Twin;

public class InstanceofRepeatedParameter {
    static boolean isTwin(Pair<Integer, ? extends Number> pair) {
        // `Integer` is one of the types that `? extends Number` contains.
        return pair instanceof Twin<Integer>; // javac: error
    }

    public static void main(String[] args) {
        System.out.println(isTwin(new Twin<Integer>()));
    }
}
