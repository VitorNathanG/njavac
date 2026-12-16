// Constant and runtime shift expressions with long shift distances.
public class ShiftLongConst {
    public static void main(String[] args) {
        int x = 7;
        int y = x << 40L;
        int z = 3;
        z <<= 40L;
        long a = -1L >>> 62L;
        long b = -1L >>> 1L;
        long c = 5L << -2L;
        long d = -128L >> 3L;
        long e = -16L >>> 4;
        int f = -1000 >>> 40L;
        System.out.println(y);
        System.out.println(z);
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(d);
        System.out.println(e);
        System.out.println(f);
    }
}
