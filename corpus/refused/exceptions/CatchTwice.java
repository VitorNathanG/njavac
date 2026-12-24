public class CatchTwice {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (RuntimeException e) {
        } catch (IllegalStateException e) { // error: NJS0001
        }
    }
}
