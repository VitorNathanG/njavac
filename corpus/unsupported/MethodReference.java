public class MethodReference {
    public static void main(String[] args) {
        Runnable r = System.out::println; // error: NJP0001
    }
}
