public class FinallyDiscardsBreak {
    public static void main(String[] args) {
        while (true) {
            try {
                Integer.parseInt("a");
            } catch (NumberFormatException e) {
                break;
            } finally {
                return;
            }
        }
        System.out.println(); // error: NJS0001
    }
}
