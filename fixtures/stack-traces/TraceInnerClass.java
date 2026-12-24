public class TraceInnerClass {
    int divisor;

    class Inner {
        int value =
            initial();

        Inner() {
            int before = 1;
            value += before;
        }

        class Deep
                extends Inner {
            int quotient() {
                return value
                    / divisor;
            }
        }
    }

    int initial() {
        return divisor == 1
            ? 1 / (divisor - 1)
            : 2;
    }

    public static void main(String[] args) {
        TraceInnerClass outer = new TraceInnerClass();
        try {
            outer
                .new Inner()
                .new Deep()
                .quotient();
        } catch (ArithmeticException e) {
            e.printStackTrace();
        }
        outer.divisor = 1;
        outer.new Inner();
    }
}
