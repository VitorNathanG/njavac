public class ExprAssignIncUnaryPlus {
    public static void main(String[] args) {
        // Wide-slot (exact slot 257) updates and compound assign paired with a live canary at slot 1 (257 & 0xff).
        {
            int canary = 777;
            int pad0;
            long p00, p01, p02, p03, p04, p05, p06, p07, p08, p09;
            long p10, p11, p12, p13, p14, p15, p16, p17, p18, p19;
            long p20, p21, p22, p23, p24, p25, p26, p27, p28, p29;
            long p30, p31, p32, p33, p34, p35, p36, p37, p38, p39;
            long p40, p41, p42, p43, p44, p45, p46, p47, p48, p49;
            long p50, p51, p52, p53, p54, p55, p56, p57, p58, p59;
            long p60, p61, p62, p63, p64, p65, p66, p67, p68, p69;
            long p70, p71, p72, p73, p74, p75, p76, p77, p78, p79;
            long p80, p81, p82, p83, p84, p85, p86, p87, p88, p89;
            long p90, p91, p92, p93, p94, p95, p96, p97, p98, p99;
            long q00, q01, q02, q03, q04, q05, q06, q07, q08, q09;
            long q10, q11, q12, q13, q14, q15, q16, q17, q18, q19;
            long q20, q21, q22, q23, q24, q25, q26;
            int w = 50;
            w++;
            System.out.println(w);
            System.out.println(canary);
            ++w;
            System.out.println(w);
            w--;
            System.out.println(w);
            --w;
            System.out.println(w);
            System.out.println(10 + (++w));
            System.out.println(10 + (w++));
            System.out.println(10 + (w += 1000));
            System.out.println(w);
            System.out.println(canary);
        }

        // Chained assignment, runtime widening, narrowing, and parenthesized targets.
        int a, b;
        a = b = 3;
        System.out.println(a);
        System.out.println(b);

        int iv = 5;
        long lv;
        long rl = 1L + (lv = iv);
        double dv;
        double rd = 1.0 + (dv = iv);
        System.out.println(rl);
        System.out.println(lv);
        System.out.println(rd);
        System.out.println(dv);

        byte ba, bb;
        int raw = 300;
        ba = bb = (byte) raw;
        System.out.println(ba);
        System.out.println(bb);

        int px;
        (px) = 1;
        System.out.println(((px)) += 2);
        System.out.println((px)++);
        System.out.println(++(px));
        System.out.println((px)--);
        System.out.println(--(px));
        System.out.println(px);

        // Value-position compound assignments: sub-int narrowing before DUP, evaluation order,
        // cross-family narrowing, iinc / wide iinc / overflow boundaries, shifts, and category-2 DUP2.
        char ch = 65535;
        int rc = (ch += 1);
        System.out.println(rc);
        System.out.println((int) ch);

        byte cb = 120;
        int rcb = (cb += (cb = 10));
        System.out.println(rcb);
        System.out.println(cb);

        int ex = 1;
        System.out.println(ex += (ex = 5));
        System.out.println(ex);

        int ca = 2, cb2 = 3;
        ca += cb2 += 4;
        System.out.println(ca);
        System.out.println(cb2);

        int ix = -5;
        int rix = 10 + (ix += 2.5f);
        System.out.println(rix);
        System.out.println(ix);

        int ci = 100;
        System.out.println(ci += 5);
        System.out.println(ci -= 128);
        int r128 = (ci -= -128);
        System.out.println(r128);
        System.out.println(ci += 1000);
        System.out.println(ci -= 32768);
        int r32768 = (ci -= -32768);
        System.out.println(r32768);
        System.out.println(ci -= -32769);
        System.out.println(ci);

        byte sb = -125;
        int rsb = 10 + (sb >>>= 25);
        System.out.println(rsb);
        System.out.println(sb);
        int si = -125;
        int rsi = 10 + (si >>>= 2);
        System.out.println(rsi);
        System.out.println(si);
        long sl = 1L;
        long dist = 40L;
        long rsl = 1L + (sl <<= dist);
        System.out.println(rsl);
        System.out.println(sl);

        long cl = 10L;
        System.out.println(1L + (cl += 2L));
        System.out.println(cl);
        double cd = 4.0;
        System.out.println(1.0 + (cd *= 2.5));
        System.out.println(cd);

        // Prefix vs postfix ++/-- across all 7 numeric types on live stacks + unparenthesized -u++.
        int u = 5;
        int nu = -u++;
        System.out.println(nu);
        System.out.println(u);

        byte ub = 127;
        System.out.println(10 + (ub++));
        System.out.println(ub);
        ub = 127;
        System.out.println(10 + (++ub));
        System.out.println(ub);
        System.out.println(10 + (--ub));
        System.out.println(10 + (ub--));
        System.out.println(ub);

        char uc = 65535;
        System.out.println(10 + (uc++));
        System.out.println((int) uc);
        System.out.println(10 + (--uc));
        System.out.println((int) uc);
        System.out.println(10 + (uc--));
        System.out.println((int) uc);
        uc = 65535;
        System.out.println((int) (++uc));
        System.out.println((int) uc);

        short us = 32767;
        System.out.println(10 + (++us));
        System.out.println(us);
        System.out.println(10 + (us--));
        System.out.println(us);
        System.out.println(10 + (us++));
        System.out.println(us);
        System.out.println(10 + (--us));
        System.out.println(us);
        System.out.println(10 + (us += 1));
        System.out.println(us);

        int ui = 40;
        System.out.println(10 + (ui++));
        System.out.println(10 + (++ui));
        System.out.println(10 + (ui--));
        System.out.println(10 + (--ui));
        System.out.println(ui);

        long ul = 100L;
        System.out.println(1L + (ul++));
        System.out.println(1L + (++ul));
        System.out.println(1L + (ul--));
        System.out.println(1L + (--ul));
        System.out.println(ul);

        float uf = 1.5f;
        System.out.println(2.0f + (uf++));
        System.out.println(2.0f + (++uf));
        System.out.println(2.0f + (uf--));
        System.out.println(2.0f + (--uf));
        System.out.println(uf);

        double ud = 3.5;
        System.out.println(2.0 + (ud++));
        System.out.println(2.0 + (++ud));
        System.out.println(2.0 + (ud--));
        System.out.println(2.0 + (--ud));
        System.out.println(ud);

        // Constant and non-final runtime unary +, plus JLS 3.10.1 min-magnitude bounds.
        char rch = 'A';
        byte nb = -5;
        short ns = -7;
        long nl = 7L;
        float nf = -0.0f;
        double nd = -0.0;
        System.out.println(+rch);
        System.out.println(+nb);
        System.out.println(+ns);
        System.out.println(+iv);
        System.out.println(+nl);
        System.out.println(+nf);
        System.out.println(+nd);
        System.out.println(+'A');
        byte bConst = +1;
        System.out.println(bConst);
        System.out.println(-2_147_483_648);
        System.out.println(-9_223_372_036_854_775_808L);
        System.out.println(- -2147483648);
        System.out.println(+-2147483648);
        System.out.println(~-2147483648);

        // Mid-statement DA with branches and arithmetic.
        int mda1;
        boolean mdaRes = ((mda1 = 1) > 0) && (mda1 < 2);
        System.out.println(mdaRes);
        System.out.println(mda1);
        int mda2;
        int mdaSum = (mda2 = 2) + mda2;
        System.out.println(mdaSum);
    }
}
