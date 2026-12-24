public class ExceptionsFinallyTrace {
    static int divide(int value) {
        return 1 / value;
    }

    static int last(int value) {
        try {
            divide(value);
        } finally {
            value--;

            divide(value);
        }
        return value;
    }

    static int returned(int value) {
        try {
            return divide(value);
        } finally {
            divide(value - 2);
        }
    }

    static void print(int method, int value) {
        try {
            System.out.println(method == 0 ? last(value) : returned(value));
        } catch (ArithmeticException e) {
            StackTraceElement[] trace = e.getStackTrace();
            for (int i = 0; i < trace.length; i++) {
                System.out.println(trace[i].getMethodName() + ":" + trace[i].getLineNumber());
            }
        }
    }

    public static void main(String[] args) {
        for (int i = 0; i < 4; i++) {
            print(0, i);
            print(1, i);
        }
        returned(0);
    }
}
