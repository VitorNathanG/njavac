public class AssignFinalInLoop {
    public static void main(String[] args) {
        final int x;
        while (args.length == 0) {
            x = 1; // error: NJS0001
        }
    }
}
