public class AssertMessageAssigned {
    public static void main(String[] args) {
        final int value;
        try {
            assert false : (value = 1);
        } catch (AssertionError e) {
            value = 2; // error: NJS0001
        }
    }
}
