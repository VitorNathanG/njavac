// Compound assignment of negative constants on narrowing and wide targets.
public class CompoundNegConst {
    public static void main(String[] args) {
        char  c = 'a';  c -= -100;
        short s = 1;    s -= -30000;
        byte  b = 5;    b -= -100;
        char  d = 'a';  d += -50;
        char  e = 'a';  e -= -40000;
        long  lg = 5;   lg -= -5L;
        double db = 5;  db -= -2.0;
        System.out.println((int) c);
        System.out.println(s);
        System.out.println(b);
        System.out.println((int) d);
        System.out.println((int) e);
        System.out.println(lg);
        System.out.println(db);
    }
}
