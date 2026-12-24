public class FinallyAssignedInClause {
    public static void main(String[] args) {
        final int value;
        try {
            Integer.parseInt("a");
        } catch (NumberFormatException e) {
            value = 1;
            return;
        } finally {
            value = 2; // error: NJS0001
        }
    }
}
