public class CatchFinalAssignedInBranch {
    public static void main(String[] args) {
        final int value;
        try {
            if (args.length > 0) {
                value = 1;
                while (true) {
                    System.out.println();
                }
            }
        } catch (RuntimeException e) {
            value = 0; // error: NJS0001
        }
    }
}
