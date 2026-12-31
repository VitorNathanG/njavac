public class DeadAssignmentBeforeFinally {
    public static void main(String[] args) {
        final int x;
        try {
            System.out.println("block");
        } catch (IllegalStateException e) {
            if (false) {
                x = 1;
            }
        } finally {
            x = 2; // error: NJS0001
        }
        System.out.println(x);
    }
}
