public class WhileDeadFinalDu {
    public static void main(String[] args) {
        final int x;
        boolean c = false;
        while (c) {
            if (false) {
                x = 1;
            }
        }
        x = 2; // error: NJS0001
        System.out.println(x);
    }
}
