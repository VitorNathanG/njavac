package traces;

public class Outer {
    public static int divide(int a, int b) {
        return a / b;
    }

    public static void start(int[] values) {
        new traces.inner.Failing(values);
    }
}
