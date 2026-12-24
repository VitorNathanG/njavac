public class CatchUnnamed {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (RuntimeException _) { // error: NJP1001
        }
    }
}
