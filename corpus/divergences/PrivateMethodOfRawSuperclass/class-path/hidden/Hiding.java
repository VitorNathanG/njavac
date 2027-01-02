package hidden;

/** A generic class with a `private` method. */
public class Hiding<T> {
    private int run() {
        return 1;
    }

    public int call() {
        return run();
    }
}
