public class AmbiguousFirstComponent {
    static void m(int first, int... rest) {
    }

    static void m(int... all) {
    }

    static void call() {
        m(1, 2); // error: NJS0001
    }
}
