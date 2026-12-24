public class AccessorInitialization {
    public static void main(String[] args) {
        try {
            System.out.println(Host.Nested.read(null));
        } catch (NullPointerException e) {
            System.out.println("no object");
        }
    }
}
