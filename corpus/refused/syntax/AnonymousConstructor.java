public class AnonymousConstructor {
    public static void main(String[] args) {
        System.out.println(new Object() {
            AnonymousConstructor() { // error: NJP0001
            }
        } != null);
    }
}
