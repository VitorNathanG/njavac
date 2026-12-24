public class AnonymousOfFinalClass {
    static final class Closed {
    }

    public static void main(String[] args) {
        System.out.println(new Closed() { // error: NJS0001
        } != null);
    }
}
