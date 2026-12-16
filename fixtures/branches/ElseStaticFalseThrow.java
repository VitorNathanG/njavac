public class ElseStaticFalseThrow {
    public static void main(String[] args) {
        int a = 2;
        int b = 1;
        if (a < b) {
            System.out.println("then");
        } else {
            if ((1 / 0 == 0) && false) {}
        }
    }
}
