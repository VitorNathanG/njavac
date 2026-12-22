public class ArraysStoreConversions {
    static void byteIdentity() {
        byte v = -7;
        byte[] init = {v};
        byte[][] nested = {{v}};
        byte[] stored = new byte[2];
        stored[0] = v;
        byte result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortIdentity() {
        short v = -300;
        short[] init = {v};
        short[][] nested = {{v}};
        short[] stored = new short[2];
        stored[0] = v;
        short result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charIdentity() {
        char v = '\u00e9';
        char[] init = {v};
        char[][] nested = {{v}};
        char[] stored = new char[2];
        stored[0] = v;
        char result = (stored[1] = v);
        System.out.println("" + (int) init[0] + " " + (int) nested[0][0] + " " + (int) stored[0] + " " + (int) stored[1] + " " + (int) result);
    }

    static void intIdentity() {
        int v = 16777217;
        int[] init = {v};
        int[][] nested = {{v}};
        int[] stored = new int[2];
        stored[0] = v;
        int result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void longIdentity() {
        long v = 9007199254740993L;
        long[] init = {v};
        long[][] nested = {{v}};
        long[] stored = new long[2];
        stored[0] = v;
        long result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void floatIdentity() {
        float v = 0.1f;
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void doubleIdentity() {
        double v = 0.1;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void booleanIdentity() {
        boolean v = true;
        boolean[] init = {v};
        boolean[][] nested = {{v}};
        boolean[] stored = new boolean[2];
        stored[0] = v;
        boolean result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteToShort() {
        byte v = -7;
        short[] init = {v};
        short[][] nested = {{v}};
        short[] stored = new short[2];
        stored[0] = v;
        short result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteToInt() {
        byte v = -7;
        int[] init = {v};
        int[][] nested = {{v}};
        int[] stored = new int[2];
        stored[0] = v;
        int result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteToLong() {
        byte v = -7;
        long[] init = {v};
        long[][] nested = {{v}};
        long[] stored = new long[2];
        stored[0] = v;
        long result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteToFloat() {
        byte v = -7;
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteToDouble() {
        byte v = -7;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortToInt() {
        short v = -300;
        int[] init = {v};
        int[][] nested = {{v}};
        int[] stored = new int[2];
        stored[0] = v;
        int result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortToLong() {
        short v = -300;
        long[] init = {v};
        long[][] nested = {{v}};
        long[] stored = new long[2];
        stored[0] = v;
        long result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortToFloat() {
        short v = -300;
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortToDouble() {
        short v = -300;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charToInt() {
        char v = '\u00e9';
        int[] init = {v};
        int[][] nested = {{v}};
        int[] stored = new int[2];
        stored[0] = v;
        int result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charToLong() {
        char v = '\u00e9';
        long[] init = {v};
        long[][] nested = {{v}};
        long[] stored = new long[2];
        stored[0] = v;
        long result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charToFloat() {
        char v = '\u00e9';
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charToDouble() {
        char v = '\u00e9';
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void intToLong() {
        int v = 16777217;
        long[] init = {v};
        long[][] nested = {{v}};
        long[] stored = new long[2];
        stored[0] = v;
        long result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void intToFloat() {
        int v = 16777217;
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void intToDouble() {
        int v = 16777217;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void longToFloat() {
        long v = 9007199254740993L;
        float[] init = {v};
        float[][] nested = {{v}};
        float[] stored = new float[2];
        stored[0] = v;
        float result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void longToDouble() {
        long v = 9007199254740993L;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void floatToDouble() {
        float v = 0.1f;
        double[] init = {v};
        double[][] nested = {{v}};
        double[] stored = new double[2];
        stored[0] = v;
        double result = (stored[1] = v);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteLowerBound() {
        byte[] init = {-128};
        byte[][] nested = {{-128}};
        byte[] stored = new byte[2];
        stored[0] = -128;
        byte result = (stored[1] = -128);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void byteUpperBound() {
        byte[] init = {127};
        byte[][] nested = {{127}};
        byte[] stored = new byte[2];
        stored[0] = 127;
        byte result = (stored[1] = 127);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortLowerBound() {
        short[] init = {-32768};
        short[][] nested = {{-32768}};
        short[] stored = new short[2];
        stored[0] = -32768;
        short result = (stored[1] = -32768);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void shortUpperBound() {
        short[] init = {32767};
        short[][] nested = {{32767}};
        short[] stored = new short[2];
        stored[0] = 32767;
        short result = (stored[1] = 32767);
        System.out.println("" + init[0] + " " + nested[0][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void charLowerBound() {
        char[] init = {0};
        char[][] nested = {{0}};
        char[] stored = {1, 1};
        stored[0] = 0;
        char result = (stored[1] = 0);
        System.out.println("" + (int) init[0] + " " + (int) nested[0][0] + " " + (int) stored[0] + " " + (int) stored[1] + " " + (int) result);
    }

    static void charUpperBound() {
        char[] init = {65535};
        char[][] nested = {{65535}};
        char[] stored = new char[2];
        stored[0] = 65535;
        char result = (stored[1] = 65535);
        System.out.println("" + (int) init[0] + " " + (int) nested[0][0] + " " + (int) stored[0] + " " + (int) stored[1] + " " + (int) result);
    }

    static void covariantReferences() {
        String s = "text";
        Object[] init = {s, null, "other"};
        Object[][] nested = {{s}, {null}};
        Object[] stored = new Object[2];
        stored[0] = s;
        Object result = (stored[1] = s);
        System.out.println("" + init[0] + " " + init[1] + " " + init[2] + " " + nested[0][0] + " " + nested[1][0] + " " + stored[0] + " " + stored[1] + " " + result);
        String[] strings = {"x"};
        Object[] arrays = {strings, new int[0], null};
        System.out.println(arrays[1] != null);
        Object alias = (arrays[1] = strings);
        System.out.println(arrays[0] == strings);
        System.out.println(arrays[1] == strings);
        System.out.println(alias == strings);
        System.out.println(arrays[2]);
        Object[][] rows = {new String[]{"x"}, {"y"}, null};
        System.out.println("" + rows.length + " " + rows[0][0] + " " + rows[1][0] + " " + rows[2]);
    }

    static void nullElements() {
        String[] init = {null};
        int[][] nested = {null, {1}};
        String[] stored = {"a", "b"};
        stored[0] = null;
        Object result = (stored[1] = null);
        System.out.println("" + init[0] + " " + nested[0] + " " + nested[1][0] + " " + stored[0] + " " + stored[1] + " " + result);
    }

    static void mixedLongElements() {
        int i = 7;
        long[] l = {1, i, 'a'};
        System.out.println(l[0]);
        long r = (l[0] = i);
        System.out.println("" + l[0] + " " + l[1] + " " + l[2] + " " + r);
    }

    public static void main(String[] args) {
        byteIdentity();
        shortIdentity();
        charIdentity();
        intIdentity();
        longIdentity();
        floatIdentity();
        doubleIdentity();
        booleanIdentity();
        byteToShort();
        byteToInt();
        byteToLong();
        byteToFloat();
        byteToDouble();
        shortToInt();
        shortToLong();
        shortToFloat();
        shortToDouble();
        charToInt();
        charToLong();
        charToFloat();
        charToDouble();
        intToLong();
        intToFloat();
        intToDouble();
        longToFloat();
        longToDouble();
        floatToDouble();
        byteLowerBound();
        byteUpperBound();
        shortLowerBound();
        shortUpperBound();
        charLowerBound();
        charUpperBound();
        covariantReferences();
        nullElements();
        mixedLongElements();
    }
}
