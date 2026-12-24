public class AmbiguousWithoutArguments {
    static void m(String... all) {
    }

    static void m(Integer... all) {
    }

    static void call() {
        m(); // error: NJS0001
    }
}
