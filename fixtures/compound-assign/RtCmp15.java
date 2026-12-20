public class RtCmp15 {
    public static void main(String[] args) {
        byte b = -125;
        b <<= 2;
        System.out.println(b);
        b = -125;
        b >>= 25;
        System.out.println(b);
        b = -125;
        b >>>= 25;
        System.out.println(b);
        short s = -32765;
        s <<= 3;
        System.out.println(s);
        s = -32765;
        s >>= 20;
        System.out.println(s);
        s = -32765;
        s >>>= 20;
        System.out.println(s);
        char c = 0x8003;
        c <<= 2;
        System.out.println((int) c);
        c = 0x8003;
        c >>>= 4;
        System.out.println((int) c);
    }
}
