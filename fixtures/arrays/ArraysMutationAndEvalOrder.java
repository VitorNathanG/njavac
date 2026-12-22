public class ArraysMutationAndEvalOrder {
    static int calls;
    static byte[] bytes;
    static short[] shorts;
    static char[] chars;
    static int[] ints;
    static long[] longs;
    static float[] floats;
    static double[] doubles;
    static boolean[] booleans;
    static String[] strings;
    static Object[] objects;

    static byte[] getBytes() {
        System.out.print("a");
        return bytes;
    }

    static short[] getShorts() {
        System.out.print("a");
        return shorts;
    }

    static char[] getChars() {
        System.out.print("a");
        return chars;
    }

    static int[] getInts() {
        System.out.print("a");
        return ints;
    }

    static long[] getLongs() {
        System.out.print("a");
        return longs;
    }

    static float[] getFloats() {
        System.out.print("a");
        return floats;
    }

    static double[] getDoubles() {
        System.out.print("a");
        return doubles;
    }

    static boolean[] getBooleans() {
        System.out.print("a");
        return booleans;
    }

    static String[] getStrings() {
        System.out.print("a");
        return strings;
    }

    static Object[] getObjects() {
        System.out.print("a");
        return objects;
    }

    static int i() {
        System.out.print("i");
        return calls++ & 1;
    }

    static int rhs(int value) {
        System.out.print("r");
        return value;
    }

    static void byteMutations() {
        byte r;
        bytes = new byte[]{127, 127};
        getBytes()[i()] = (byte) rhs(5);
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (getBytes()[i()] = (byte) rhs(5));
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
        bytes = new byte[]{127, 127};
        getBytes()[i()] += rhs(3);
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (getBytes()[i()] += rhs(3));
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
        bytes = new byte[]{127, 127};
        getBytes()[i()]++;
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (getBytes()[i()]++);
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
        bytes = new byte[]{127, 127};
        ++getBytes()[i()];
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (++getBytes()[i()]);
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
        bytes = new byte[]{127, 127};
        getBytes()[i()]--;
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (getBytes()[i()]--);
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
        bytes = new byte[]{127, 127};
        --getBytes()[i()];
        System.out.println(" " + bytes[0] + " " + bytes[1]);
        r = (--getBytes()[i()]);
        System.out.println(" " + r + " " + bytes[0] + " " + bytes[1]);
    }

    static void shortMutations() {
        short r;
        shorts = new short[]{32767, 32767};
        getShorts()[i()] = (short) rhs(5);
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (getShorts()[i()] = (short) rhs(5));
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
        shorts = new short[]{32767, 32767};
        getShorts()[i()] += rhs(3);
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (getShorts()[i()] += rhs(3));
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
        shorts = new short[]{32767, 32767};
        getShorts()[i()]++;
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (getShorts()[i()]++);
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
        shorts = new short[]{32767, 32767};
        ++getShorts()[i()];
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (++getShorts()[i()]);
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
        shorts = new short[]{32767, 32767};
        getShorts()[i()]--;
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (getShorts()[i()]--);
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
        shorts = new short[]{32767, 32767};
        --getShorts()[i()];
        System.out.println(" " + shorts[0] + " " + shorts[1]);
        r = (--getShorts()[i()]);
        System.out.println(" " + r + " " + shorts[0] + " " + shorts[1]);
    }

    static void charMutations() {
        char r;
        chars = new char[]{65535, 65535};
        getChars()[i()] = (char) rhs(5);
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (getChars()[i()] = (char) rhs(5));
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
        chars = new char[]{65535, 65535};
        getChars()[i()] += rhs(3);
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (getChars()[i()] += rhs(3));
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
        chars = new char[]{65535, 65535};
        getChars()[i()]++;
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (getChars()[i()]++);
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
        chars = new char[]{65535, 65535};
        ++getChars()[i()];
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (++getChars()[i()]);
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
        chars = new char[]{65535, 65535};
        getChars()[i()]--;
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (getChars()[i()]--);
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
        chars = new char[]{65535, 65535};
        --getChars()[i()];
        System.out.println(" " + (int) chars[0] + " " + (int) chars[1]);
        r = (--getChars()[i()]);
        System.out.println(" " + (int) r + " " + (int) chars[0] + " " + (int) chars[1]);
    }

    static void intMutations() {
        int r;
        ints = new int[]{2147483647, 2147483647};
        getInts()[i()] = rhs(5);
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (getInts()[i()] = rhs(5));
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
        ints = new int[]{2147483647, 2147483647};
        getInts()[i()] += rhs(3);
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (getInts()[i()] += rhs(3));
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
        ints = new int[]{2147483647, 2147483647};
        getInts()[i()]++;
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (getInts()[i()]++);
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
        ints = new int[]{2147483647, 2147483647};
        ++getInts()[i()];
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (++getInts()[i()]);
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
        ints = new int[]{2147483647, 2147483647};
        getInts()[i()]--;
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (getInts()[i()]--);
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
        ints = new int[]{2147483647, 2147483647};
        --getInts()[i()];
        System.out.println(" " + ints[0] + " " + ints[1]);
        r = (--getInts()[i()]);
        System.out.println(" " + r + " " + ints[0] + " " + ints[1]);
    }

    static void longMutations() {
        long r;
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        getLongs()[i()] = rhs(5);
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (getLongs()[i()] = rhs(5));
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        getLongs()[i()] += rhs(3);
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (getLongs()[i()] += rhs(3));
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        getLongs()[i()]++;
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (getLongs()[i()]++);
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        ++getLongs()[i()];
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (++getLongs()[i()]);
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        getLongs()[i()]--;
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (getLongs()[i()]--);
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
        longs = new long[]{9223372036854775807L, 9223372036854775807L};
        --getLongs()[i()];
        System.out.println(" " + longs[0] + " " + longs[1]);
        r = (--getLongs()[i()]);
        System.out.println(" " + r + " " + longs[0] + " " + longs[1]);
    }

    static void floatMutations() {
        float r;
        floats = new float[]{1.5f, 1.5f};
        getFloats()[i()] = rhs(5);
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (getFloats()[i()] = rhs(5));
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
        floats = new float[]{1.5f, 1.5f};
        getFloats()[i()] += rhs(3);
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (getFloats()[i()] += rhs(3));
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
        floats = new float[]{1.5f, 1.5f};
        getFloats()[i()]++;
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (getFloats()[i()]++);
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
        floats = new float[]{1.5f, 1.5f};
        ++getFloats()[i()];
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (++getFloats()[i()]);
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
        floats = new float[]{1.5f, 1.5f};
        getFloats()[i()]--;
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (getFloats()[i()]--);
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
        floats = new float[]{1.5f, 1.5f};
        --getFloats()[i()];
        System.out.println(" " + floats[0] + " " + floats[1]);
        r = (--getFloats()[i()]);
        System.out.println(" " + r + " " + floats[0] + " " + floats[1]);
    }

    static void doubleMutations() {
        double r;
        doubles = new double[]{-0.5, -0.5};
        getDoubles()[i()] = rhs(5);
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (getDoubles()[i()] = rhs(5));
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
        doubles = new double[]{-0.5, -0.5};
        getDoubles()[i()] += rhs(3);
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (getDoubles()[i()] += rhs(3));
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
        doubles = new double[]{-0.5, -0.5};
        getDoubles()[i()]++;
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (getDoubles()[i()]++);
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
        doubles = new double[]{-0.5, -0.5};
        ++getDoubles()[i()];
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (++getDoubles()[i()]);
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
        doubles = new double[]{-0.5, -0.5};
        getDoubles()[i()]--;
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (getDoubles()[i()]--);
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
        doubles = new double[]{-0.5, -0.5};
        --getDoubles()[i()];
        System.out.println(" " + doubles[0] + " " + doubles[1]);
        r = (--getDoubles()[i()]);
        System.out.println(" " + r + " " + doubles[0] + " " + doubles[1]);
    }

    static void booleanMutations() {
        booleans = new boolean[]{false, true};
        boolean r;
        getBooleans()[i()] = rhs(1) == 1;
        r = (getBooleans()[i()] = rhs(1) == 0);
        System.out.println(" " + r + " " + booleans[0] + " " + booleans[1]);
        getBooleans()[i()] &= rhs(1) == 0;
        r = (getBooleans()[i()] |= rhs(1) == 1);
        System.out.println(" " + r + " " + booleans[0] + " " + booleans[1]);
        getBooleans()[i()] ^= rhs(1) == 1;
        r = (getBooleans()[i()] ^= rhs(1) == 1);
        System.out.println(" " + r + " " + booleans[0] + " " + booleans[1]);
    }

    static String replaceAndReturn(String[] a, String value) {
        a[0] = "replaced";
        return value;
    }

    static void referenceMutations() {
        strings = new String[]{"s0", "s1"};
        getStrings()[i()] = "t" + rhs(0);
        String r = (getStrings()[i()] = "u" + rhs(1));
        System.out.println(" " + r + " " + strings[0] + " " + strings[1]);
        getStrings()[i()] += rhs(2);
        r = (getStrings()[i()] += rhs(3));
        System.out.println(" " + r + " " + strings[0] + " " + strings[1]);
        strings[0] += replaceAndReturn(strings, "x");
        System.out.println(strings[0]);
        objects = new Object[]{"o0", null};
        getObjects()[i()] += "x" + rhs(4);
        Object o = (getObjects()[i()] += "y");
        System.out.println(" " + o + " " + objects[0] + " " + objects[1]);
    }

    static void parenthesizedTargets() {
        int[] a = {1, 2};
        (a[0]) = 7;
        (a[1])++;
        ++(a[1]);
        int r = ((a[0])) += 3;
        System.out.println(r + " " + a[0] + " " + a[1] + " " + (a)[1]);
        new int[]{1}[0] = 2;
        System.out.println(new int[]{1}[0] = 3);
        System.out.println(new int[]{4}[0]++);
        System.out.println(-a[0] + " " + ~a[1] + " " + (byte) a[0]);
    }

    static void narrowedValues() {
        byte[] b = {127};
        int r = (b[0] += 1);
        int r2 = ++b[0];
        System.out.println(r + " " + r2 + " " + b[0]);
        int x;
        int[] a = {5};
        a[x = 0] = x;
        System.out.println(a[0] + " " + x);
    }

    static void branchingOperands(boolean c, boolean p, boolean q, int n) {
        int[] a = {10, 20};
        a[0] = c ? 1 : 2;
        a[1] += c ? 1 : 2;
        int[][] m = new int[n][c ? 1 : 2];
        int[] choice = {c ? 1 : 2, n};
        boolean[] tests = {a[0] < a[1], p && q, !c};
        System.out.println(a[0] + " " + a[1] + " " + m.length + " " + m[0].length + " " + choice[0] + " " + choice[1]);
        System.out.println(tests[0] + " " + tests[1] + " " + tests[2]);
        a[c ? 0 : 1] = 2;
        String[] s = {"s", null};
        s[0] += c ? "x" : "y";
        s[c ? 1 : 0] += "z";
        boolean[] b = {true, false};
        b[0] &= p && q;
        boolean r = (b[1] = p || q);
        System.out.println(a[0] + " " + a[1] + " " + s[0] + " " + s[1] + " " + b[0] + " " + b[1] + " " + r);
        if (b[0] = c) {
            System.out.println("then " + b[0]);
        } else {
            System.out.println("else " + b[0]);
        }
    }

    static void definiteAssignment() {
        int x;
        int[][] m = new int[x = 2][x + 1];
        int y;
        int[] a = {y = 4, y + 1};
        final int[] fixed = {0, 0, 0};
        for (int k = 0; k < 3; k++) {
            fixed[k] = k * k;
            fixed[k] += a[1];
            fixed[0]++;
        }
        System.out.println(m.length + " " + m[1].length + " " + a[0] + " " + a[1]);
        System.out.println(fixed[0] + " " + fixed[1] + " " + fixed[2]);
    }

    public static void main(String[] args) {
        byteMutations();
        shortMutations();
        charMutations();
        intMutations();
        longMutations();
        floatMutations();
        doubleMutations();
        booleanMutations();
        referenceMutations();
        parenthesizedTargets();
        narrowedValues();
        branchingOperands(true, true, false, 3);
        branchingOperands(false, true, true, 1);
        definiteAssignment();
    }
}
