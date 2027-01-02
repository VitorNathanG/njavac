package steps;

public class Step<E extends Exception> implements AutoCloseable {
    private final String name;
    private final E failure;

    public Step(String name, E failure) {
        this.name = name;
        this.failure = failure;
    }

    public E failure() {
        return failure;
    }

    public void close() throws E {
        System.out.println("close " + name);
        if (failure != null) {
            throw failure;
        }
    }
}
