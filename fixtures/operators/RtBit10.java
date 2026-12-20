public class RtBit10 {
    public static void main(String[] args) {
        int x = -12345;
        int y = 0x0f0f_0055;
        x &= y;
        System.out.println(x);
        x |= 0x5000_0002;
        System.out.println(x);
        x ^= 0x8000_00ff;
        System.out.println(x);
        x <<= 3;
        System.out.println(x);
        x >>= 4;
        System.out.println(x);
        x >>>= 5;
        System.out.println(x);
        long a = -5_000_000_009L;
        long b = 0x1_0f0f_0055L;
        a &= b;
        System.out.println(a);
        a |= 0x9000_0000_0000_0003L;
        System.out.println(a);
        a ^= 0x0001_0000_0000_00ffL;
        System.out.println(a);
        a <<= 3;
        System.out.println(a);
        a >>= 5;
        System.out.println(a);
        a >>>= 7;
        System.out.println(a);
    }
}
