public class ArrayCompoundNullBeforeRhs {
    static int side(String label, int value) {
        System.out.print(label + ";");
        return value;
    }

    static int boom(String label) {
        System.out.print(label + ";");
        int zero = 0;
        return 1 / zero;
    }

    public static void main(String[] args) {
        int[] a = null;
        a[side("i", 0)] += boom("b");
    }
}
