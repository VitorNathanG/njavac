public class TraceAnonymousClass {
    int divisor;

    static class Base {
        Base(
                int first,
                int second) {
            System.out.println(
                first
                    / second);
        }
    }

    void run(int value) {
        try {
            new Base(
                value,
                divisor) {
            };
        } catch (ArithmeticException e) {
            e.printStackTrace();
        }
        divisor++;
        new
            Base(
                value,
                divisor) {
            int field =
                value
                    / (divisor - 1);
        };
    }

    public static void main(String[] args) {
        new TraceAnonymousClass()
            .run(6);
    }
}
