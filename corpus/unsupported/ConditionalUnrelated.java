public class ConditionalUnrelated {
    public static void main(String[] args) {
        System.out.println("" + (args.length == 0 ? "a" : new StringBuilder())); // error: NJS1001
    }
}
