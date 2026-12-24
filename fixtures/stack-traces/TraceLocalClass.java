public class TraceLocalClass {
    int divisor;

    void run(int first, long second) {
        class Quotient {
            long value =
                first
                    / divisor;

            Quotient(
                int offset) {
                value +=
                    offset / (second - 2);
            }

            Quotient again() {
                return
                    new Quotient(
                        3);
            }
        }
        class Wide
                extends Quotient {
            Wide() {
                super(
                    1);
            }
        }
        try {
            new Wide()
                .again();
        } catch (ArithmeticException e) {
            e.printStackTrace();
        }
        divisor++;
        new Quotient(5)
            .again();
    }

    public static void main(String[] args) {
        new TraceLocalClass()
            .run(6, 2L);
    }
}
