import hidden.Hiding;

/** A class does not inherit a `private` method, so it cannot clash with one of an interface. */
public class PrivateMethodOfRawSuperclass {
    interface Running {
        default void run() {
            System.out.println("default");
        }
    }

    static class Both extends Hiding implements Running { // javac: error
    }

    public static void main(String[] args) {
        Both both = new Both();
        both.run();
        System.out.println(both.call());
    }
}
