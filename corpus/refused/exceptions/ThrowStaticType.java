public class ThrowStaticType {
    static void run() {
        Exception error = new RuntimeException();
        throw error; // error: NJS0001
    }
}
