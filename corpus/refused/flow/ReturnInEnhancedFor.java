public class ReturnInEnhancedFor {
    static int first(int[] values) { for (int value : values) return value; } // error: NJS0001

    public static void main(String[] args) {
        first(new int[1]);
    }
}
