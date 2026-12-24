public class UnboxedArgument {
    static void m(int i) {
    }

    public static void main(String[] args) {
        Integer i = 1;
        m(i); // error: NJS1001
    }
}
