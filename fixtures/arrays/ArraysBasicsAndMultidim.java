public class ArraysBasicsAndMultidim {
    static int a, b[], c[][];
    static int[] x, y[];
    static final String[] TEXT = {"t0", "t1"};

    static int sum(int values[]) {
        int total = 0;
        for (int i = 0, n[] = values; i < n.length; i++) {
            total += n[i];
        }
        return total;
    }

    static int rows(int[] values[]) {
        return values.length;
    }

    static int bracketed(int n)[] {
        return new int[]{n, n + 1};
    }

    static int[] mixed(int n)[] {
        return new int[][]{{n}, {n, n}};
    }

    static void primitives() {
        boolean[] z = {true, false};
        byte[] b = {-128, 127, 'a'};
        short[] s = {-32768, 32767, 'b'};
        char[] c = {0, 65535, 'c'};
        int[] i = {-2147483648, 2147483647};
        long[] j = {-9223372036854775808L, 9223372036854775807L};
        float[] f = {-0.0f, 1.5f, 0.0f / 0.0f};
        double[] d = {-0.0, 1.5, 1.0 / 0.0};
        System.out.println(z[0] + " " + z[1]);
        System.out.println(b[0] + " " + b[1] + " " + b[2]);
        System.out.println(s[0] + " " + s[1] + " " + s[2]);
        System.out.println((int) c[0] + " " + (int) c[1] + " " + c[2]);
        System.out.println(i[0] + " " + i[1]);
        System.out.println(j[0] + " " + j[1]);
        System.out.println(f[0] + " " + f[1] + " " + f[2]);
        System.out.println(d[0] + " " + d[1] + " " + d[2]);
        System.out.println((new boolean[1])[0] + " " + (new byte[1])[0] + " " + (new short[1])[0] + " " + (int) (new char[1])[0]);
        System.out.println((new int[1])[0] + " " + (new long[1])[0] + " " + (new float[1])[0] + " " + (new double[1])[0] + " " + (new Object[1])[0]);
        byte bi = 1;
        short si = 2;
        char ci = 1;
        System.out.println(b[bi] + " " + s[si] + " " + i[ci] + " " + i['\1']);
        System.out.println(new int[bi].length + " " + new int[si].length + " " + new int[ci].length + " " + new int['a'].length);
    }

    static void dimensions() {
        int[][] full = new int[2][3];
        full[1][2] = 7;
        System.out.println(full.length + " " + full[0].length + " " + full[1][2] + " " + full[0][2]);
        int[][][] trailing = new int[2][3][];
        System.out.println(trailing[1].length + " " + trailing[1][2]);
        int[][] partial = new int[2][];
        partial[0] = new int[4];
        System.out.println(partial[0].length + " " + partial[1]);
        String[][][] cube = new String[2][2][2];
        cube[1][0][1] = "deep";
        System.out.println(cube[1][0][1] + " " + cube[0][0][0]);
        int[][] ragged = {{1, 2}, {}, {,}, {3}};
        for (int r = 0; r < ragged.length; r++) {
            System.out.print(ragged[r].length + ":" + sum(ragged[r]) + " ");
        }
        System.out.println();
        int[][] zero = new int[0][5];
        System.out.println(zero.length);
    }

    static void bracketPositions() {
        a = 1;
        b = new int[]{2, 3};
        c = new int[][]{{4}};
        x = b;
        y = c;
        System.out.println(a + " " + b[1] + " " + c[0][0] + " " + x[0] + " " + y[0][0]);
        int p, q[] = {5}, r[][] = {{6}, q};
        p = r[1][0];
        System.out.println(p + " " + q[0] + " " + r[0][0]);
        System.out.println(sum(bracketed(4)) + " " + rows(mixed(3)) + " " + mixed(3)[1].length);
    }

    static void printing() {
        System.out.println(new char[]{'a', 'b'});
        System.out.print(new char[]{'c'});
        System.out.println();
        int[] none = null;
        char[][] noRows = null;
        String[] noStrings = null;
        System.out.println(none);
        System.out.println(noRows);
        System.out.println(noStrings);
        System.out.println("concat " + none + noRows + (null + "!") + noStrings);
        String s = "s";
        s += none;
        System.out.println(s);
        System.out.println(TEXT[0] + TEXT[1] + TEXT.length);
    }

    static void copies() {
        int[] original = {1, 2};
        int[] copy = original.clone();
        copy[0] = 9;
        System.out.println((copy != original) + " " + original[0] + " " + copy[0]);
        int[][] rows = {{1}, {2}};
        int[][] shallow = rows.clone();
        System.out.println((shallow != rows) + " " + (shallow[0] == rows[0]) + " " + rows.clone().clone().length);
        String[] strings = {"a"};
        String[] stringsCopy = strings.clone();
        rows.clone();
        System.out.println(stringsCopy[0] + " " + (stringsCopy != strings));
        long[] wide = {5L};
        System.out.println(wide.clone()[0]);
    }

    static void conditions() {
        boolean[] flags = {true, false};
        int k;
        if (flags[0]) {
            System.out.println("first");
        }
        if (!flags[1] && flags[k = 0]) {
            System.out.println("second " + k);
        }
        while (flags[0]) {
            flags[0] = flags[1];
        }
        flags[1] |= true;
        boolean[] assigned;
        if ((assigned = flags.clone())[1]) {
            System.out.println(assigned.length);
        }
        System.out.println(flags[0] + " " + flags[1] + " " + (flags[0] ? 1 : 2));
    }

    static void covariance() {
        String[] strings = {"v"};
        Object[] objects = strings;
        Object[] rows = new int[][]{{1}};
        Object any = strings;
        Object[][] nested = new String[][]{{"n"}};
        System.out.println(objects[0] + " " + rows.length + " " + (any == objects) + " " + nested[0][0]);
        objects[0] = "w";
        System.out.println(strings[0]);
    }

    static void conditionalTypes(boolean c) {
        int[] ints = {1};
        long[] longs = {2L};
        int[][] ints2 = {{1}, {2}};
        long[][] longs2 = {{3L}};
        int[][][] ints3 = {{{1}}};
        long[][][] longs3 = {{{1L}}, {{2L}}};
        String[] strings = {"s"};
        Object[] objects = {"o"};
        Object o = c ? ints : longs;
        System.out.println(o == ints);
        Object[] rows = c ? ints2 : longs2;
        System.out.println(rows.length + " " + (c ? ints2 : longs2).length);
        Object[] mixed = c ? ints2 : strings;
        System.out.println(mixed.length + " " + (c ? strings : ints2).length);
        Object[][] deep = c ? ints3 : longs3;
        System.out.println(deep.length + " " + deep[0].length);
        Object textOrInts = c ? "text" : ints;
        System.out.println(textOrInts == ints);
        System.out.println((c ? objects : strings)[0] + " " + (c ? strings : null == objects ? null : TEXT)[0]);
        System.out.println((c ? objects : (c ? strings : TEXT))[0]);
        System.out.println((!c ? objects : (c ? strings : TEXT))[0]);
        Object[] cloned = (c ? ints2 : longs2).clone();
        System.out.println(cloned.length + " " + (cloned[0] == ints2[0]));
        (c ? strings : ints2)[0] = c ? "stored" : ints;
        System.out.println(strings[0] + " " + (ints2[0] == ints));
        if (!c) {
            (c ? ints2 : strings)[0] += "x";
            System.out.println(strings[0]);
        }
    }

    public static void main(String args[]) {
        System.out.println(args.length);
        primitives();
        dimensions();
        bracketPositions();
        printing();
        copies();
        conditions();
        covariance();
        conditionalTypes(true);
        conditionalTypes(false);
    }
}
