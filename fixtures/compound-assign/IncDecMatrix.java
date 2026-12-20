public class IncDecMatrix {
    public static void main(String[] args) {
        byte b = 127; ++b; System.out.println(b); b++; System.out.println(b); --b; System.out.println(b); b--; System.out.println(b);
        short s = 32767; ++s; System.out.println(s); s++; System.out.println(s); --s; System.out.println(s); s--; System.out.println(s);
        char c = 65535; ++c; System.out.println((int) c); c++; System.out.println((int) c); --c; System.out.println((int) c); c--; System.out.println((int) c);
        int i = 2147483647; ++i; System.out.println(i); i++; System.out.println(i); --i; System.out.println(i); i--; System.out.println(i);
        long l = 5_000_000_000L; ++l; System.out.println(l); l++; System.out.println(l); --l; System.out.println(l); l--; System.out.println(l);
        float f = -2.25f; ++f; System.out.println(f); f++; System.out.println(f); --f; System.out.println(f); f--; System.out.println(f);
        double d = 9.75; ++d; System.out.println(d); d++; System.out.println(d); --d; System.out.println(d); d--; System.out.println(d);
    }
}
