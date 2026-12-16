public class LiveStackBoolean {
    public static void main(String[] args) {
        int a = 1;
        int b = 2;
        boolean t = true;
        boolean f = false;

        // Direct println over live PrintStream receiver (both outcomes).
        System.out.println(a < b);
        System.out.println(a > b);

        // Bitwise and compound boolean ops with live left operand.
        boolean r = t & (a < b);
        System.out.println(r);
        r = t & (a > b);
        System.out.println(r);
        r = f ^ (f || false);
        System.out.println(r);
        r ^= (t || false);
        System.out.println(r);
        r &= (a > b);
        System.out.println(r);

        // Nested live-stack boolean comparisons (stack depth >= 3, full_frame).
        System.out.println((a < b) == (b < a));
        System.out.println((a < b) == (b > a));
        System.out.println((a > b) != (b < a));

        // Short-circuit (with throwing RHS guards), negated logicals (jump_when == true),
        // and statically decided forms over a live stack.
        System.out.println((a > b) && (1 / 0 == 0));
        System.out.println((a < b) || (1 / 0 == 0));
        System.out.println(false && (1 / 0 == 0));
        System.out.println(true || (1 / 0 == 0));
        System.out.println(!(a < b && b == 2));
        System.out.println(!(a > b && (1 / 0 == 0)));
        System.out.println(!(a > b || b == 3));
        System.out.println(!(a > b || b == 2));
        System.out.println((a < b && a > b) || (b == 2));
        System.out.println(!(a > b) && (t || (a == 0)));
        System.out.println((a > b) || (b == 2));
        System.out.println((a > b) || (b == 3));
        System.out.println(t && false);
        System.out.println(f || true);

        // Wide numeric and NaN comparisons (both FCMPG/DCMPG and FCMPL/DCMPL, both polarities).
        long la = 10L;
        long lb = 20L;
        float fn = 0.0f / 0.0f;
        double dn = 0.0 / 0.0;
        System.out.println(la < lb);
        System.out.println(la > lb);
        System.out.println(fn < 1.0f);
        System.out.println(!(fn < 1.0f));
        System.out.println(fn > 1.0f);
        System.out.println(fn != fn);
        System.out.println(dn <= 0.0);
        System.out.println(dn >= 0.0);
        System.out.println(!(dn >= 0.0));
        System.out.println(dn == dn);
    }
}
