public class BoxedArgument {
    static void m(Object o) {
    }

    public static void main(String[] args) {
        m(1); // error: NJS1001
    }
}
