public class LongBit {
    public static void main(String[] args) {
        long a = -5_000_000_007L;
        long b = 0x1_0000_0035L;
        int s = 5;
        long and = a & b;
        long or = a | b;
        long xor = a ^ b;
        long not = ~a;
        long shl = a << s;
        long shr = a >> s;
        long ushr = a >>> s;
        long shlLong = a << b;
        long shrLong = a >> b;
        long ushrLong = a >>> b;
        System.out.println(and);
        System.out.println(or);
        System.out.println(xor);
        System.out.println(not);
        System.out.println(shl);
        System.out.println(shr);
        System.out.println(ushr);
        System.out.println(shlLong);
        System.out.println(shrLong);
        System.out.println(ushrLong);
    }
}
