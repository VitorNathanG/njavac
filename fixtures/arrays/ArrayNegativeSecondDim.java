public class ArrayNegativeSecondDim {
    static int side(String label, int value) {
        System.out.print(label + ";");
        return value;
    }

    public static void main(String[] args) {
        int[][] m = new int[side("d1", 0)][side("d2", -1)];
    }
}
