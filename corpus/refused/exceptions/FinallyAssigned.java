public class FinallyAssigned {
    public static void main(String[] args) {
        final int value;
        try {
            value = Integer.parseInt("1");
        } finally {
            value = 2; // error: NJS0001
        }
    }
}
