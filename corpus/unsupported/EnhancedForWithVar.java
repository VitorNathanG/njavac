public class EnhancedForWithVar {
    public static void main(String[] args) {
        for (
                var arg // error: NJP1001
                : args) {
            System.out.println(arg);
        }
    }
}
