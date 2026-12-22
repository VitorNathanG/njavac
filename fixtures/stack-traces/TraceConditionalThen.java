public class TraceConditionalThen {
    public static void main(String[] args) {
        int zero = args.length;
        int x = zero == 0
            ? 1 / zero
            : 2;
        System.out.println(x);
    }
}
