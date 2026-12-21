public class ConditionalExpr {
    public static void main(String[] args) {
        boolean ct = true, cf = false;
        byte bv = 12;
        short sv = 300;
        char ch = 'A';
        int iv = 17;
        long lv = 1_000_000_000_003L;
        float fv = 2.5f;
        double dv = 4.25;

        // Typed-local numeric pairings under both condition polarities.
        byte bt1 = ct ? bv : 127, bf1 = cf ? bv : 127;
        byte bt2 = ct ? 127 : bv, bf2 = cf ? 127 : bv;
        short bsConst = true ? (byte) 1 : (short) 2;
        short st1 = ct ? sv : 32767, sf1 = cf ? sv : 32767;
        short st2 = ct ? 32767 : sv, sf2 = cf ? 32767 : sv;
        short st3 = ct ? bv : sv, sf3 = cf ? bv : sv;
        short st4 = ct ? sv : bv, sf4 = cf ? sv : bv;
        char ct1 = ct ? ch : 66, cf1 = cf ? ch : 66;
        char ct2 = ct ? 66 : ch, cf2 = cf ? 66 : ch;
        System.out.println(bt1);
        System.out.println(bf1);
        System.out.println(bt2);
        System.out.println(bf2);
        System.out.println(bsConst);
        System.out.println(st1);
        System.out.println(sf1);
        System.out.println(st2);
        System.out.println(sf2);
        System.out.println(st3);
        System.out.println(sf3);
        System.out.println(st4);
        System.out.println(sf4);
        System.out.println((int) ct1);
        System.out.println((int) cf1);
        System.out.println((int) ct2);
        System.out.println((int) cf2);

        // Overload selection: char vs int promotion under both polarities, plus abrupt 1 / 0.
        System.out.println(ct ? 'A' : 66);
        System.out.println(cf ? 'A' : 66);
        System.out.println(ct ? 'A' : -1);
        System.out.println(cf ? 'A' : -1);
        System.out.println(ct ? (byte) 65 : 'B');
        System.out.println(cf ? (byte) 65 : 'B');
        System.out.println(ct ? ch : (byte) -1);
        System.out.println(cf ? ch : (byte) -1);
        System.out.println(ct ? (byte) -1 : ch);
        System.out.println(cf ? (byte) -1 : ch);
        System.out.println(true ? 'A' : 1 / 0);

        // Runtime cross-stack-family numeric ternaries across both arm positions and all four cond shapes.
        System.out.println(ct ? iv : lv);
        System.out.println(cf ? iv : lv);
        System.out.println(ct ? lv : iv);
        System.out.println(cf ? lv : iv);
        System.out.println(ct ? iv : dv);
        System.out.println(cf ? iv : dv);
        System.out.println(ct ? dv : iv);
        System.out.println(cf ? dv : iv);
        System.out.println(ct ? lv : fv);
        System.out.println(cf ? lv : fv);
        System.out.println(ct ? fv : dv);
        System.out.println(cf ? fv : dv);
        System.out.println(true ? iv : lv);
        System.out.println(false ? lv : iv);
        int cfA1;
        System.out.println(((cfA1 = 1) > 0 || true) ? iv : dv);
        System.out.println(cfA1);
        int cfA2;
        System.out.println(((cfA2 = 2) > 0 && false) ? dv : iv);
        System.out.println(cfA2);

        // Right-associativity, unparenthesized middle-arm assignment, constant-folded arm type
        // conversion, untaken / 0 arm, live stacks, and no vacuous StackMapTable local leak.
        System.out.println(cf ? 1 : ct ? 2 : 3);
        System.out.println(cf ? 1 : cf ? 2 : 3);
        int m = 5;
        int rm1 = cf ? m = 7 : 3;
        System.out.println(rm1 + m);
        int rm2 = ct ? m = 7 : 3;
        System.out.println(rm2 + m);
        System.out.println(ct ? 10 : 1 / 0);
        System.out.println(cf ? 1 / 0 : 20);
        System.out.println((true ? 1 : 2L) << 40);
        System.out.println((true ? 1 : 2.0) / 2);
        System.out.println((true ? 1 : 2.0f) / 2);
        System.out.println(1 + (ct ? 2L : 3L));
        System.out.println(1 + (cf ? 2L : 3L));
        System.out.println(1.0 + (ct ? 2 : 3.5));
        System.out.println(1.0 + (cf ? 2 : 3.5));
        int unusedLocal;
        if (true ? true : false) {
            if (iv > 0) {
                System.out.println(iv);
            }
        }

        // Boolean ?: in value position, constant-left short-circuiting, always-true runtime arms,
        // and asymmetric mid-expression assignments materialized as boolean values.
        int x = 1, y = 2, z = 3;
        System.out.println(ct ? (x < y) : (y > z));
        System.out.println(cf ? (x < y) : (y > z));
        System.out.println(true ? (x < y) : (1 / 0 == 0));
        System.out.println(false ? (1 / 0 == 0) : (x < y));
        int vx1;
        boolean vr1 = ct && ((vx1 = 1) > 0 && vx1 == 1);
        System.out.println(vr1);
        int vx2;
        boolean vr2 = cf || ((vx2 = 2) > 0 && vx2 == 9);
        System.out.println(vr2);
        int vx3;
        boolean vr3 = ct ? ((vx3 = 3) > 0 && vx3 == 3) : false;
        System.out.println(vr3);
        int b3;
        boolean rb3 = true && (((b3 = 1) > 0 || true) ? (b3 == 1) : (1 / 0 == 0));
        System.out.println(rb3);
        System.out.println(b3);
        int b4;
        boolean rb4 = false || (((b4 = 2) > 0 && false) ? (1 / 0 == 0) : (b4 == 2));
        System.out.println(rb4);
        System.out.println(b4);
        int t1;
        boolean rt1 = ct ? ((t1 = 1) > 0 || true) : ((t1 = 2) > 0 || true);
        System.out.println(rt1);
        System.out.println(t1);
        int t2;
        boolean rt2 = cf ? ((t2 = 1) > 0 || true) : ((t2 = 2) > 0 || true);
        System.out.println(rt2);
        System.out.println(t2);

        // Branch-position constant-condition and live-stack boolean conditional branches.
        if (true ? (x < y) : (1 / 0 == 0)) {
            System.out.println(101);
        }
        if (true ? (y < x) : (1 / 0 == 0)) {
            System.out.println(102);
        } else {
            System.out.println(103);
        }
        if (false ? (1 / 0 == 0) : (x < y)) {
            System.out.println(104);
        }
        if (false ? (1 / 0 == 0) : (y < x)) {
            System.out.println(105);
        } else {
            System.out.println(106);
        }
        System.out.println(!(ct ? (x < y) : (y > z)));
        System.out.println(!(cf ? (x < y) : (y > z)));
        System.out.println(10 + (((ct ? (x < y) : (y > z)) && ct) ? 1 : 2));
        System.out.println(10 + (((cf ? (x < y) : (y > z)) && ct) ? 1 : 2));

        // Nested ternary same-PC branch merges (including interior category-2 live local).
        {
            int nx;
            int nr1 = ct ? 1 : ((nx = 2) > 0 ? nx : 3);
            int nr2 = cf ? 1 : ((nx = 2) > 0 ? nx : 3);
            System.out.println(nr1);
            System.out.println(nr2);
            long x2;
            int live = 7;
            int nr3 = ct ? 1 : ((x2 = 2L) > 0L ? (int) x2 : 3);
            int nr4 = cf ? 1 : ((x2 = 2L) > 0L ? (int) x2 : 3);
            System.out.println(nr3 + live);
            System.out.println(nr4 + live);
        }

        // Statically true and false runtime conditions in value and branch positions.
        {
            int a1;
            int v1 = 10 + (((a1 = 1) > 0 || true) ? a1 : (1 / 0));
            int a2;
            int v2 = 10 + (((a2 = 2) > 0 && false) ? (1 / 0) : a2);
            System.out.println(v1);
            System.out.println(v2);
            int b1;
            if (((b1 = 3) > 0 || true) ? (b1 == 3) : (1 / 0 == 0)) {
                System.out.println(b1);
            }
            int b1f;
            if (((b1f = 3) > 0 || true) ? (b1f == 9) : (1 / 0 == 0)) {
                System.out.println(0);
            } else {
                System.out.println(b1f + 1);
            }
            int b2;
            if (((b2 = 4) > 0 && false) ? (1 / 0 == 0) : (b2 == 4)) {
                System.out.println(b2);
            }
            int b2f;
            if (((b2f = 4) > 0 && false) ? (1 / 0 == 0) : (b2f == 9)) {
                System.out.println(0);
            } else {
                System.out.println(b2f + 1);
            }
        }

        // Non-falling-through and falling-through conditional arms plus nested statically known runtime branches.
        if (ct ? true : (1 / 0 == 0)) {
            System.out.println(201);
        }
        if (!(ct ? false : (1 / 0 == 0))) {
            System.out.println(202);
        }
        if (ct ? (cf ? false : false) : ct) {
            System.out.println(203);
        } else {
            System.out.println(204);
        }
        if (cf ? (ct ? false : false) : ct) {
            System.out.println(205);
        }
        if (!(ct ? (cf ? true : true) : cf)) {
            System.out.println(206);
        } else {
            System.out.println(207);
        }
        if (!(cf ? (ct ? true : true) : cf)) {
            System.out.println(208);
        }

        // Short-circuiting and non-short-circuiting && and || chains under both runtime polarities.
        {
            int lx, ly;
            if (!(ct && (((lx = 1) > 0 || true) && ((ly = 2) > 0 || true)))) {
                System.out.println(0);
            } else {
                System.out.println(lx + ly);
            }
            if (!(cf && (((lx = 3) > 0 || true) && ((ly = 4) > 0 || true)))) {
                System.out.println(301);
            }
            int lx2, ly2, lz2;
            if (!(ct && ((ct ? (((lx2 = 1) == 1 && lx2 > 0) || true) : (((ly2 = 2) == 2 && ly2 > 0) || true)) && ((lz2 = 3) > 0 || true)))) {
                System.out.println(0);
            } else {
                System.out.println(lz2);
            }
            int lx3, ly3, lz3;
            if (!(ct && ((cf ? (((lx3 = 1) == 1 && lx3 > 0) || true) : (((ly3 = 2) == 2 && ly3 > 0) || true)) && ((lz3 = 5) > 0 || true)))) {
                System.out.println(0);
            } else {
                System.out.println(lz3);
            }
            int ox, oy;
            if (cf || (((ox = 6) > 0 && false) || ((oy = 7) > 0 && false))) {
                System.out.println(0);
            } else {
                System.out.println(ox + oy);
            }
            if (ct || (((ox = 8) > 0 && false) || ((oy = 9) > 0 && false))) {
                System.out.println(302);
            }
            int ox2, oy2, oz2;
            if (cf || ((ct ? (((ox2 = 1) == 1 && ox2 > 0) && false) : (((oy2 = 2) == 2 && oy2 > 0) && false)) || ((oz2 = 11) > 0 && false))) {
                System.out.println(0);
            } else {
                System.out.println(oz2);
            }
            int ox3, oy3, oz3;
            if (cf || ((cf ? (((ox3 = 1) == 1 && ox3 > 0) && false) : (((oy3 = 2) == 2 && oy3 > 0) && false)) || ((oz3 = 12) > 0 && false))) {
                System.out.println(0);
            } else {
                System.out.println(oz3);
            }
        }

        // Condition-position mid-condition assignments, negated else-arm visibility,
        // distinct branch-target local frames, and JLS 16.1.5 definite assignment.
        {
            boolean flag = true;
            int fx;
            if (flag &= (fx = 1) < 0) {
                System.out.println(fx);
            } else {
                System.out.println(fx + 10);
            }
            System.out.println(flag);
            int bx, by;
            if (((bx = 1) > 0) & ((by = 2) > 0)) {
                System.out.println(bx + by);
            } else {
                System.out.println(bx + by + 10);
            }
            int cx;
            if ((boolean) ((cx = 3) > 0)) {
                System.out.println(cx);
            } else {
                System.out.println(cx + 10);
            }
            int ex1;
            if (!(ct && (ex1 = 4) > 0)) {
                System.out.println(0);
            } else {
                System.out.println(ex1);
            }
            int ex2;
            if (cf || (ex2 = 5) < 0) {
                System.out.println(0);
            } else {
                System.out.println(ex2);
            }
            int ex3;
            System.out.println((cf || (ex3 = 6) < 0) ? 0 : ex3);
            int ex4;
            if (ct && (ex4 = 1) > 0) {
                if (ex4 < 2) {
                    System.out.println(ex4);
                }
            }
            int ex5;
            if (!((!(ct && (ex5 = 1) > 0 && ex5 == 1)) && ct)) {
                System.out.println(ct);
            }
            int f1b, f1x, f1y;
            if ((ct || (f1b = 1) < 0) ? ((f1x = 1) > 0 || true) : ((f1y = 2) > 0 && false)) {
                System.out.println(f1x);
            } else {
                System.out.println(f1b + f1y);
            }
            int f2b, f2x, f2y;
            if ((cf || (f2b = 1) < 0) ? ((f2x = 1) > 0 || true) : ((f2y = 2) > 0 && false)) {
                System.out.println(f2x);
            } else {
                System.out.println(f2b + f2y);
            }
            int da1;
            if (ct ? (da1 = 7) == 7 : false) {
                System.out.println(da1);
            }
            int da2;
            if (ct ? true : true) {
                da2 = 8;
            }
            System.out.println(da2);

            // Polarity-specific fallthrough frames where the taken fallthrough polarity
            // assigns a local that is not assigned on the opposite side.
            int fOr1;
            if ((ct && (fOr1 = 1) > 0) || (cf && (fOr1 = 2) > 0)) {
                System.out.println(fOr1);
            }
            int fOr2;
            if ((cf && (fOr2 = 1) > 0) || (ct && (fOr2 = 2) > 0)) {
                System.out.println(fOr2);
            }
            int fAnd1;
            if (!((cf || (fAnd1 = 3) < 0) && (ct || (fAnd1 = 4) < 0))) {
                System.out.println(fAnd1);
            }
            int fAnd2;
            if (!((ct || (fAnd2 = 3) < 0) && (cf || (fAnd2 = 4) < 0))) {
                System.out.println(fAnd2);
            }
            int negX1, negY1;
            if (!(ct ? ((negX1 = 1) > 0 && false) : ((negY1 = 2) > 0 || true))) {
                System.out.println(negX1);
            } else {
                System.out.println(negY1);
            }
            int negX2, negY2;
            if (!(cf ? ((negX2 = 1) > 0 && false) : ((negY2 = 2) > 0 || true))) {
                System.out.println(negX2);
            } else {
                System.out.println(negY2);
            }
        }
    }
}
