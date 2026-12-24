public class ExitStatus {
    static int status(int value) {
        System.out.println("status " + value);
        return value;
    }

    public static void main(String[] args) {
        System.err.print("before");
        try {
            System.exit(status(3));
        } finally {
            System.out.println("not reached");
        }
        System.out.println("not reached either");
    }
}
