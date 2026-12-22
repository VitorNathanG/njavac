public class TraceConditionalElse {
    public static void main(String[] args) {
        int zero = args.length;
        int x = zero != 0
            ? 1
            : 2 % zero;
        System.out.println(x);
    }
}
