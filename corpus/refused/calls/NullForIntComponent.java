public class NullForIntComponent {
    static void m(int... all) {
    }

    static void call() {
        m(1, null); // error: NJS0001
    }
}
