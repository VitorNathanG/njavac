public class ByteArith {
    public static void main(String[] args) {
        byte a = 100;
        byte b = 50;
        byte c = (byte) (a + b);
        int d = a + b;
        System.out.println(c);
        System.out.println(d);
        byte na = -100;
        byte nb = -50;
        byte nc = (byte) (na + nb);
        int nd = na + nb;
        System.out.println(nc);
        System.out.println(nd);
    }
}
