public class UnboxNumberArgument {
    static void m(int i) {
    }

    static void call(Number n) {
        m(n); // error: NJS0001
    }
}
