public class ThrowUndeclared {
    public static void main(String[] args) {
        throw new Exception(); // error: NJS0001
    }
}
