import rawbound.Bounded;

/** Raw `Comparable` is a supertype of the bound `Comparable<?>` of the type variable. */
public class AssignedThroughRawBound {
    public static void main(String[] args) {
        Bounded.integer = Bounded.ofUnknown().value; // javac: error
        System.out.println(Bounded.integer);
    }
}
