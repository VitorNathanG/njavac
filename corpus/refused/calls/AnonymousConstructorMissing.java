public class AnonymousConstructorMissing {
    static class Base {
        Base(int value) {
        }
    }

    public static void main(String[] args) {
        System.out.println(new Base("text") { // error: NJS0001
        } != null);
    }
}
