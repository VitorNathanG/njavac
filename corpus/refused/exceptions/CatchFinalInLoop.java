public class CatchFinalInLoop {
    public static void main(String[] args) {
        final int value;
        while (true) {
            try {
                value = Integer.parseInt("1"); // error: NJS0001
                break;
            } catch (NumberFormatException e) {
            }
        }
    }
}
