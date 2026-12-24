public class ConditionalUnrelated {
    public static void main(String[] args) {
        Object o = args.length == 0 ? "a" : new StringBuilder(); // error: NJS1001
    }
}
