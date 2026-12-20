public class RtCmp4 {
    public static void main(String[] args) {
        int a = 5;
        int x = -1024;
        x <<= a;
        System.out.println(x);
        x >>= 3;
        System.out.println(x);
        x >>>= a;
        System.out.println(x);
        int y = -1;
        y <<= 33;
        System.out.println(y);
        y >>= 1;
        System.out.println(y);
        y >>>= 40;
        System.out.println(y);
    }
}
