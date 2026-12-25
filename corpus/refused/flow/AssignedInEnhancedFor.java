public class AssignedInEnhancedFor {
    public static void main(String[] args) {
        final String last;
        for (String arg : args) {
            last = arg; // error: NJS0001
        }
    }
}
