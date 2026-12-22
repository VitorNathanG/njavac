public class ArraysReferenceUses {
    static int[] arr = {1, 2};
    static int evaluated;

    static int[] make() {
        System.out.print("make ");
        return arr;
    }

    static int next(int value) {
        evaluated++;
        return value;
    }

    static String pick(Object o) {
        return "Object";
    }

    static String pick(Object[] o) {
        return "Object[]";
    }

    static String pick(String[] o) {
        return "String[]";
    }

    static String pickElement(Object o) {
        return "Object";
    }

    static String pickElement(String o) {
        return "String";
    }

    static void compare(boolean c) {
        String[] strings = {"hi"};
        Object[] objects = strings;
        int[] ints = {1};
        long[] longs = {1L};
        int[][] ints2 = {{1}};
        Object o = ints;
        System.out.println((strings == objects) + " " + (objects == strings) + " " + (strings != objects));
        System.out.println((o == ints) + " " + (ints == o) + " " + (o != ints));
        System.out.println(((c ? ints : longs) == new String[0]) + " " + (new String[0] == (c ? ints : longs)));
        System.out.println(((c ? ints : longs) == o) + " " + (o == (c ? ints : longs)));
        System.out.println(((c ? ints2 : strings)[0] == "hi") + " " + ("hi" == (c ? ints2 : strings)[0]));
        System.out.println((ints == null) + " " + (null != ints));
    }

    static void overloads(boolean c) {
        int[][] ints2 = {{1}};
        long[][] longs2 = {{1L}};
        String[] strings = {"hi"};
        System.out.println(pick(c ? ints2 : strings) + " " + pick(c ? ints2 : longs2) + " " + pick(strings));
        System.out.println(pick(ints2) + " " + pick(ints2[0]) + " " + pick(c ? ints2[0] : longs2[0]));
        System.out.println(pickElement(strings[0]) + " " + pickElement((c ? ints2 : strings)[0]));
    }

    static void switches() {
        int[] a = {5, 6, 7};
        char[] chars = {'x', 'y'};
        String[] s = {"one", "two", "other"};
        for (int i = 0; i < 3; i++) {
            switch (a[next(i)]) {
                case 5:
                    System.out.print("five ");
                    break;
                case 6:
                    System.out.print("six ");
                    break;
                default:
                    System.out.print("many ");
            }
            switch (s[next(i)]) {
                case "one":
                    System.out.print("1 ");
                    break;
                case "two":
                    System.out.print("2 ");
                    break;
                default:
                    System.out.print("? ");
            }
            switch (chars[i & 1]) {
                case 'x':
                    System.out.println("X");
                    break;
                default:
                    System.out.println("not X");
            }
        }
        System.out.println(evaluated);
    }

    static void receivers() {
        ArraysReferenceUses.arr[1] = 8;
        ArraysReferenceUses.arr[0] += ArraysReferenceUses.arr[1];
        ArraysReferenceUses.arr[1]--;
        System.out.println(ArraysReferenceUses.arr[0] + " " + ArraysReferenceUses.arr[1] + " " + ArraysReferenceUses.arr.length);
        System.out.println((ArraysReferenceUses.arr.clone() != arr) + " " + ArraysReferenceUses.arr.clone()[0]);
        System.out.println((arr)[1] + " " + (arr).length + " " + (arr).clone().length);
        System.out.println(make()[0]);
        System.out.println(ArraysReferenceUses.make()[1]);
        System.out.println(make().length);
        System.out.println(make().clone()[1]);
        System.out.println(new int[1].length + " " + new int[3][4].length + " " + new int[2].clone().length);
        System.out.println(new int[3][4][2].length + " " + new int[]{7, 8}[1] + " " + (new int[3])[2]);
    }

    static void shadowed() {
        int[][] ArraysReferenceUses = {{1, 2, 3}};
        int length = ArraysReferenceUses[0].length;
        System.out.println(ArraysReferenceUses.length + " " + length);
        String[] System = {"shadow"};
        show(System[0] + System.length);
    }

    static void show(String s) {
        System.out.println(s);
    }

    static void nullElementTargets(boolean c) {
        int[][] a = {{1, 2}, null};
        a[c ? 0 : 1] = a[0];
        a[0][c ? 1 : 0] = 5;
        System.out.println(a[0][0] + " " + a[0][1] + " " + (a[1] == null));
    }

    public static void main(String[] args) {
        compare(true);
        compare(false);
        overloads(true);
        switches();
        receivers();
        shadowed();
        nullElementTargets(true);
        nullElementTargets(false);
    }
}
