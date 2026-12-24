public class ExceptionsCaughtTrace {
    static void print(Throwable thrown) {
        StackTraceElement[] trace = thrown.getStackTrace();
        for (int i = 0; i < trace.length; i++) {
            System.out.println(trace[i].getMethodName() + ":" + trace[i].getLineNumber());
        }
    }

    static int divide(int a, int b) {
        return a
                / b;
    }

    static void again(RuntimeException old) {
        try {
            throw old;
        } catch (RuntimeException e) {
            print(e);
            print(
                    new Error());
        }
    }

    public static void main(String[] args) {
        try {
            System.out.println(divide(1, 1));
            divide(1,
                    0);
        } catch (ArithmeticException e) {
            print(e);
            again(e);
        }
        try {
            Object text = "a";
            Integer number = (Integer) text;
        } catch (ClassCastException e) {
            print(e);
            divide(3, args.length);
        }
    }
}
