public class ArrayCompoundStringNullBeforeRhs {
    static int side(String label, int value) {
        System.out.print(label + ";");
        return value;
    }

    static String boomStr(String label) {
        System.out.print(label + ";");
        int zero = 0;
        return "" + 1 / zero;
    }

    public static void main(String[] args) {
        String[] a = null;
        a[side("i", 0)] += boomStr("b");
    }
}
