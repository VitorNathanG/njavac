public class EnhancedForHidesLocal {
    public static void main(String[] args) {
        for (String
                args // error: NJS0001
                : args) {
        }
    }
}
