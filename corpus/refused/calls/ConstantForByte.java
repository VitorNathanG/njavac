public class ConstantForByte {
    static void m(Byte b) {
    }

    static void call() {
        m(1); // error: NJS0001
    }
}
