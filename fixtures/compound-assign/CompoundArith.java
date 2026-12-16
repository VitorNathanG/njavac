public class CompoundArith {
    public static void main(String[] args) {
        int x = 11;
        x *= 2;
        System.out.println(x);
        x /= 3;
        System.out.println(x);
        x %= 4;
        System.out.println(x);
        x &= 6;
        System.out.println(x);
        x |= 1;
        System.out.println(x);
        x ^= 5;
        System.out.println(x);
        x <<= 2;
        System.out.println(x);
        x >>= 1;
        System.out.println(x);
        x = -8;
        x >>= 1;
        System.out.println(x);
        x >>>= 1;
        System.out.println(x);
    }
}
