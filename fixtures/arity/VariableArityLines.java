public class VariableArityLines {
    static Integer none;
    static int[] empty = {};

    static int fail(Object... all) {
        throw new IllegalStateException();
    }

    static void take(int first, int... rest) {
    }

    static void run(int test) {
        switch (test) {
            case 0:
                take(1,
                    2,
                    none,
                    3);
                break;
            case 1:
                take(
                    none,
                    2);
                break;
            case 2:
                take(1,
                    2,
                    empty[0]);
                break;
            case 3:
                fail(
                    1,
                    "a"
                );
                break;
            default:
                fail(1,
                    fail(
                        2));
        }
    }

    public static void main(String[] args) {
        for (int test = 0; test < 5; test++) {
            try {
                run(test);
            } catch (RuntimeException e) {
                StackTraceElement[] trace = e.getStackTrace();
                System.out.println(trace[0].getLineNumber() + " " + trace[1].getLineNumber());
            }
        }
    }
}
