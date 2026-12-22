public class ArraysInitializerSites {
    static int[] first = {1, 2};
    static final int[][] SECOND = {{1}, {}};
    static int copied = first[0] * 10 + first[1] + SECOND[0].length;
    static String[] names = {"a", null, "c",}, empty = {}, comma = {,};
    static int trailing[] = {copied,};
    static final Object[] MIXED = {names, "text", null};

    static {
        first[0] = 9;
    }

    static int later = first[0];

    static void show(int[] a) {
        System.out.print(a.length + ":");
        for (int i = 0; i < a.length; i++) {
            System.out.print(" " + a[i]);
        }
        System.out.println();
    }

    static void show(String[] a) {
        System.out.print(a.length + ":");
        for (int i = 0; i < a.length; i++) {
            System.out.print(" " + a[i]);
        }
        System.out.println();
    }

    public static void main(String[] args) {
        show(first);
        System.out.println(SECOND.length);
        show(SECOND[0]);
        show(SECOND[1]);
        System.out.println(copied + " " + later);
        show(names);
        show(empty);
        show(comma);
        show(trailing);
        System.out.println((MIXED[0] == names) + " " + MIXED[1] + " " + MIXED[2]);
        int[] none = {}, onlyComma = {,}, one = {1,}, many = {3, 4, 5};
        show(none);
        show(onlyComma);
        show(one);
        show(many);
        int[][] rows = {{1, 2}, {}, {,}, {3,},};
        for (int i = 0; i < rows.length; i++) {
            show(rows[i]);
        }
        for (int[] a = {1, 2}, b[] = {{3}}; a[0] < 4; a[0]++) {
            System.out.println(a[0] + " " + a[1] + " " + b[0][0]);
        }
        show(new int[]{});
        show(new int[]{,});
        show(new int[]{6,});
        show(new String[][]{{"x"}, {"y", "z"}}[1]);
    }
}
