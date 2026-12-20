public class RtCmp5 {
    public static void main(String[] args) {
        long x = 5_000_000_000L;
        long y = 7L;
        x += y;
        System.out.println(x);
        x -= 13L;
        System.out.println(x);
        x *= 3L;
        System.out.println(x);
        x /= y;
        System.out.println(x);
        x %= 1_000_000_007L;
        System.out.println(x);
        long m = 0x1_2345_6789L;
        m &= 0x0_ffff_0ff0L;
        System.out.println(m);
        m |= 0x2_0000_0005L;
        System.out.println(m);
        m ^= 0x1_0001_00ffL;
        System.out.println(m);
    }
}
