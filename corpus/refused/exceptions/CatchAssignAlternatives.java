public class CatchAssignAlternatives {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (Error | RuntimeException e) {
            e = null; // error: NJS0001
        }
    }
}
