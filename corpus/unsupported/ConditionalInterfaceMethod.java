public class ConditionalInterfaceMethod {
    public static void main(String[] args) {
        System.out.println((args.length == 0 ? "a" : new StringBuilder("b")).length()); // error: NJS1001
    }
}
