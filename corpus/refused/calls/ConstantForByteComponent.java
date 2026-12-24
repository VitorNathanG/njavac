public class ConstantForByteComponent {
    static void m(byte... all) {
    }

    static void call() {
        m(1); // error: NJS0001
    }
}
