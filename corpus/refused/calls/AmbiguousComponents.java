public class AmbiguousComponents {
    static void m(int... all) {
    }

    static void m(Integer... all) {
    }

    static void call() {
        m(1); // error: NJS0001
    }
}
