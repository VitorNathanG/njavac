public class IntBit {
    public static void main(String[] args) {
        int a = -12345;
        int b = 5;
        int m = 0x0f0f_0055;
        System.out.println(a & m);
        System.out.println(a | m);
        System.out.println(a ^ m);
        System.out.println(~a);
        System.out.println(a << b);
        System.out.println(a >> b);
        System.out.println(a >>> b);
    }
}
