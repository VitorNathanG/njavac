public class TraceInitializer {
    static int n = 1;
    int ok = 1 / n--;
    int
        x
            = 1
                / n;

    TraceInitializer() {
        System.out.println("unreached");
    }

    public static void main(String[] args) {
        new TraceInitializer();
    }
}
