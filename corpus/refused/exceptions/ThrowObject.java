public class ThrowObject {
    public static void main(String[] args) {
        Object error = new RuntimeException();
        throw error; // error: NJS0001
    }
}
