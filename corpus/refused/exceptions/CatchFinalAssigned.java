public class CatchFinalAssigned {
    public static void main(String[] args) {
        final int value;
        try {
            value = Integer.parseInt("1");
        } catch (NumberFormatException e) {
            value = 0; // error: NJS0001
        }
    }
}
