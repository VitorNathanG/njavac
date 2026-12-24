public class CatchRelatedAlternatives {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (IllegalStateException | RuntimeException e) { // error: NJS0001
        }
    }
}
