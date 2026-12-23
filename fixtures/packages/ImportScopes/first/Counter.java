package scopes.first;

public class Counter {
    private static int count = 1;

    public static int next() {
        count *= 3;
        return count;
    }
}
