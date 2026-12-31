package bounds;

/** A task that throws its type parameter. */
public class Failing<T extends Exception & Failing.Rated<T>> {
    public interface Rated<T> {
        default String rate(T other) {
            return "rated";
        }
    }

    public static class Failure extends Exception implements Rated<Failure> {
        public Failure(String message) {
            super(message);
        }

        @Override
        public String rate(Failure other) {
            return "failure";
        }
    }

    public T failure;

    public void run() throws T {
        throw failure;
    }

    public static Failing<? extends Failure> task() {
        Failing<Failure> failing = new Failing<>();
        failing.failure = new Failure("failed");
        return failing;
    }
}
