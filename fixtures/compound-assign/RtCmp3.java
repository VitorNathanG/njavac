public class RtCmp3 {
    public static void main(String[] args) {
        int a = 5;
        int b = 17;
        b *= a;
        System.out.println(b);
        b /= 3;
        System.out.println(b);
        b %= a;
        System.out.println(b);
        b = 0x2d;
        b &= 0x17;
        System.out.println(b);
        b |= 0x42;
        System.out.println(b);
        b ^= 0x15;
        System.out.println(b);
    }
}
