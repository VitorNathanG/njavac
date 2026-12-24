public class ForDeadFinalDu {
    public static void main(String[] args) {
        final int x;
        boolean c = false;
        for (; c; ) {
            if (false) {
                x = 1;
            }
        }
        x = 2; // error: NJS0001
        System.out.println(x);
    }
}
