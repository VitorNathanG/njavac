public class DeadAssignmentInNestedTry {
    static int calls;

    static void step() {
        calls++;
        if (calls == 3) {
            throw new IllegalStateException();
        }
    }

    public static void main(String[] args) {
        final int x;
        try {
            try {
                if (false) {
                    x = 1;
                }
            } catch (ArithmeticException e) {
                step();
            }
            while (true) {
                step();
            }
        } catch (IllegalStateException e) {
            x = 2; // javac: error
        }
        System.out.println(x + " after " + calls);
    }
}
