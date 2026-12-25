public class ConditionalOverRawType {
    public static void main(String[] args) {
        java.util.Map map = new java.util.HashMap();
        System.out.println((args.length == 0 ? map : System.getenv()).get("")); // error: NJS1001
    }
}
