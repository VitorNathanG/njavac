public class TraceConditionalCondition {
    public static void main(String[] args) {
        int zero = args.length;
        int x =
            1 / zero > 0
                ? 1
                : 2;
        System.out.println(x);
    }
}
