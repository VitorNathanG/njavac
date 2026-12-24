public class ShortCircuitDivZero {
    public static void main(String[] args) {
        int x;
        if ((true || 1 / 0 == 0) == true) {
            x = 1;
        }
        System.out.println(x); // javac: error
    }
}
