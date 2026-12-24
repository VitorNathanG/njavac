public class BoxedConditionalArgument {
    static void m(Object o) {
    }

    public static void main(String[] args) {
        m(args.length == 0 ? 1 : null); // error: NJS1001
    }
}
