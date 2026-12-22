public class TraceStaticInitializer {
    static int zero;
    static int ratio =
        divide(
            6,
            zero);

    static int divide(int a, int b) {
        return a / b;
    }

    public static void main(String[] args) {
        System.out.println(ratio);
    }
}
