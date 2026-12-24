public class AmbiguousBoxing {
    static void m(int i, Object o) {
    }

    static void m(Integer i, Integer j) {
    }

    static void call() {
        m(1, 1); // error: NJS0001
    }
}
