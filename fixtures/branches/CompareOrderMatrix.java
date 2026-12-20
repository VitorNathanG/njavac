public class CompareOrderMatrix {
    public static void main(String[] args) {
        byte lb = -12; short ls = 400; char lc = 400; int li = 1000; long ll = 0x0000_0002_0000_0001L; float lf = 1000.0f; double ld = 1000.0;
        byte rb = 12; short rs = 400; char rc = 500; int ri = 1000; long rl = 0x0000_0001_0000_0001L; float rf = 1000.0f; double rd = 999.5;
        float fn = 0.0f / 0.0f; double dn = 0.0 / 0.0;
        System.out.println(lb < rb); System.out.println(lb < rs); System.out.println(lb < rc); System.out.println(lb < ri); System.out.println(lb < rl); System.out.println(lb < rf); System.out.println(lb < rd);
        System.out.println(ls < rb); System.out.println(ls < rs); System.out.println(ls < rc); System.out.println(ls < ri); System.out.println(ls < rl); System.out.println(ls < rf); System.out.println(ls < rd);
        System.out.println(lc < rb); System.out.println(lc < rs); System.out.println(lc < rc); System.out.println(lc < ri); System.out.println(lc < rl); System.out.println(lc < rf); System.out.println(lc < rd);
        System.out.println(li < rb); System.out.println(li < rs); System.out.println(li < rc); System.out.println(li < ri); System.out.println(li < rl); System.out.println(li < rf); System.out.println(li < rd);
        System.out.println(ll < rb); System.out.println(ll < rs); System.out.println(ll < rc); System.out.println(ll < ri); System.out.println(ll < rl); System.out.println(ll < rf); System.out.println(ll < rd);
        System.out.println(fn < rb); System.out.println(lf < rs); System.out.println(lf < rc); System.out.println(lf < ri); System.out.println(lf < rl); System.out.println(lf < rf); System.out.println(lf < rd);
        System.out.println(dn < rb); System.out.println(ld < rs); System.out.println(ld < rc); System.out.println(ld < ri); System.out.println(ld < rl); System.out.println(ld < rf); System.out.println(ld < rd);
        System.out.println(lb <= rb); System.out.println(lb <= rs); System.out.println(lb <= rc); System.out.println(lb <= ri); System.out.println(lb <= rl); System.out.println(lb <= rf); System.out.println(lb <= rd);
        System.out.println(ls <= rb); System.out.println(ls <= rs); System.out.println(ls <= rc); System.out.println(ls <= ri); System.out.println(ls <= rl); System.out.println(ls <= rf); System.out.println(ls <= rd);
        System.out.println(lc <= rb); System.out.println(lc <= rs); System.out.println(lc <= rc); System.out.println(lc <= ri); System.out.println(lc <= rl); System.out.println(lc <= rf); System.out.println(lc <= rd);
        System.out.println(li <= rb); System.out.println(li <= rs); System.out.println(li <= rc); System.out.println(li <= ri); System.out.println(li <= rl); System.out.println(li <= rf); System.out.println(li <= rd);
        System.out.println(ll <= rb); System.out.println(ll <= rs); System.out.println(ll <= rc); System.out.println(ll <= ri); System.out.println(ll <= rl); System.out.println(ll <= rf); System.out.println(ll <= rd);
        System.out.println(fn <= rb); System.out.println(lf <= rs); System.out.println(lf <= rc); System.out.println(lf <= ri); System.out.println(lf <= rl); System.out.println(lf <= rf); System.out.println(lf <= rd);
        System.out.println(dn <= rb); System.out.println(ld <= rs); System.out.println(ld <= rc); System.out.println(ld <= ri); System.out.println(ld <= rl); System.out.println(ld <= rf); System.out.println(ld <= rd);
        System.out.println(lb > rb); System.out.println(lb > rs); System.out.println(lb > rc); System.out.println(lb > ri); System.out.println(lb > rl); System.out.println(lb > rf); System.out.println(lb > rd);
        System.out.println(ls > rb); System.out.println(ls > rs); System.out.println(ls > rc); System.out.println(ls > ri); System.out.println(ls > rl); System.out.println(ls > rf); System.out.println(ls > rd);
        System.out.println(lc > rb); System.out.println(lc > rs); System.out.println(lc > rc); System.out.println(lc > ri); System.out.println(lc > rl); System.out.println(lc > rf); System.out.println(lc > rd);
        System.out.println(li > rb); System.out.println(li > rs); System.out.println(li > rc); System.out.println(li > ri); System.out.println(li > rl); System.out.println(li > rf); System.out.println(li > rd);
        System.out.println(ll > rb); System.out.println(ll > rs); System.out.println(ll > rc); System.out.println(ll > ri); System.out.println(ll > rl); System.out.println(ll > rf); System.out.println(ll > rd);
        System.out.println(fn > rb); System.out.println(lf > rs); System.out.println(lf > rc); System.out.println(lf > ri); System.out.println(lf > rl); System.out.println(lf > rf); System.out.println(lf > rd);
        System.out.println(dn > rb); System.out.println(ld > rs); System.out.println(ld > rc); System.out.println(ld > ri); System.out.println(ld > rl); System.out.println(ld > rf); System.out.println(ld > rd);
        System.out.println(lb >= rb); System.out.println(lb >= rs); System.out.println(lb >= rc); System.out.println(lb >= ri); System.out.println(lb >= rl); System.out.println(lb >= rf); System.out.println(lb >= rd);
        System.out.println(ls >= rb); System.out.println(ls >= rs); System.out.println(ls >= rc); System.out.println(ls >= ri); System.out.println(ls >= rl); System.out.println(ls >= rf); System.out.println(ls >= rd);
        System.out.println(lc >= rb); System.out.println(lc >= rs); System.out.println(lc >= rc); System.out.println(lc >= ri); System.out.println(lc >= rl); System.out.println(lc >= rf); System.out.println(lc >= rd);
        System.out.println(li >= rb); System.out.println(li >= rs); System.out.println(li >= rc); System.out.println(li >= ri); System.out.println(li >= rl); System.out.println(li >= rf); System.out.println(li >= rd);
        System.out.println(ll >= rb); System.out.println(ll >= rs); System.out.println(ll >= rc); System.out.println(ll >= ri); System.out.println(ll >= rl); System.out.println(ll >= rf); System.out.println(ll >= rd);
        System.out.println(fn >= rb); System.out.println(lf >= rs); System.out.println(lf >= rc); System.out.println(lf >= ri); System.out.println(lf >= rl); System.out.println(lf >= rf); System.out.println(lf >= rd);
        System.out.println(dn >= rb); System.out.println(ld >= rs); System.out.println(ld >= rc); System.out.println(ld >= ri); System.out.println(ld >= rl); System.out.println(ld >= rf); System.out.println(ld >= rd);
    }
}
