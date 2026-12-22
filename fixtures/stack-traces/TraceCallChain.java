public class TraceCallChain {
    static int divide(int a, int b) {
        return a +
            sum(a, b) +
            identity(a / b);
    }

    static int sum(int a, int b) {
        return a + b;
    }

    static int identity(int x) {
        return x;
    }

    static int middle(int x) {
        return identity(x) +
            divide(
                x,
                0);
    }

    public static void main(String[] args) {
        System.out.println(
            identity(1) +
                middle(2));
    }
}
