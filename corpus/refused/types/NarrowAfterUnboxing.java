public class NarrowAfterUnboxing {
    static byte m(Integer i) {
        return (byte) i; // error: NJS0001
    }
}
