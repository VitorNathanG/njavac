public class ExplicitCasts {
    public static void main(String[] args) {
        int i = -70000;
        long L = -5_000_000_123L;
        float f = -12345.75f;
        double d = 40000.625;
        long a = (long) i;
        float b = (float) i;
        double c = (double) i;
        int e = (int) L;
        float g = (float) L;
        double h = (double) L;
        int j = (int) f;
        long k = (long) f;
        double m = (double) f;
        int n = (int) d;
        long o = (long) d;
        float p = (float) d;
        int q = (byte) i;
        int r = (char) i;
        int s = (short) i;
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(e);
        System.out.println(g);
        System.out.println(h);
        System.out.println(j);
        System.out.println(k);
        System.out.println(m);
        System.out.println(n);
        System.out.println(o);
        System.out.println(p);
        System.out.println(q);
        System.out.println(r);
        System.out.println(s);
    }
}
