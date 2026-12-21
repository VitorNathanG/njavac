public class ClinitFailure {
    static {
        System.out.println(1);
    }

    static int ok = printAndReturn(2);
    static int boom = 1 / 0;

    static {
        System.out.println(3);
    }

    static int printAndReturn(int v) {
        System.out.println(v);
        return v;
    }

    public static void main(String[] args) {
        System.out.println(99);
    }
}
