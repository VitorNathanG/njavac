public class NestedAssertions {
    static class Counter {
        static class Step {
            static int next(int value) {
                assert value < 3 : "step " + value;
                return value + 1;
            }
        }
    }

    interface Checked {
        static int half(int value) {
            assert value % 2 == 0 : "half of " + value;
            return value / 2;
        }

        interface Inner {
            default int same(int value) {
                assert value != 5;
                return value;
            }
        }
    }

    interface Unchecked {
        static int same(int value) {
            return value;
        }
    }

    static class Worker implements Checked.Inner {
    }

    static void run(int value) {
        try {
            System.out.println(Counter.Step.next(value));
            System.out.println(Checked.half(value));
        } catch (AssertionError error) {
            StackTraceElement frame = error.getStackTrace()[0];
            System.out.println(error + " " + frame.getClassName() + ":" + frame.getLineNumber());
        }
        try {
            System.out.println(new Worker().same(value) + Unchecked.same(1));
        } catch (AssertionError error) {
            System.out.println(error);
        }
    }

    public static void main(String[] args) {
        run(1);
        run(2);
        run(5);
    }
}
