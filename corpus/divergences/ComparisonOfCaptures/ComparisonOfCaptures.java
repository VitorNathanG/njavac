import captures.Maps;

public class ComparisonOfCaptures {
    public static void main(String[] args) {
        // Each call has a captured type of its own, and so do the entries in its set.
        boolean same = Maps.any().entrySet() == Maps.any().entrySet(); // error: NJS0001
    }
}
