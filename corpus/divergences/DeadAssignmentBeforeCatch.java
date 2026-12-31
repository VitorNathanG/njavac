public class DeadAssignmentBeforeCatch {
    public static void main(String[] args) {
        final int x;
        try {
            if (false) {
                x = 1;
                return;
            }
            throw new IllegalStateException();
        } catch (IllegalStateException e) {
            x = 2; // error: NJS0001
        }
        System.out.println(x);
    }
}
