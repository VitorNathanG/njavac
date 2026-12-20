public class RtCmp6 {
    public static void main(String[] args) {
        long x = -65536L;
        int c = 3;
        x <<= c;
        System.out.println(x);
        x >>= 1;
        System.out.println(x);
        x >>>= c;
        System.out.println(x);
        long y = -1L;
        y <<= 65;
        System.out.println(y);
        y >>= 70;
        System.out.println(y);
        y >>>= 70;
        System.out.println(y);
    }
}
