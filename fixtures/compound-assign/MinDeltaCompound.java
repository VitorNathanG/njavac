// Compound assignment with the i32::MIN delta corner wraps modulo 2^32 for
// int targets and narrows for byte targets across both `+=` and `-=`.
public class MinDeltaCompound {
    public static void main(String[] args) {
        int  a = 0;  a -= -2147483648;
        int  b = 0;  b += -2147483648;
        byte c = 0;  c -= -2147483648;
        byte d = 0;  d += -2147483648;
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(d);
    }
}
