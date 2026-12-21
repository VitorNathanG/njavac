public class FinalLocalsAndConstants {
    public static void main(final String[] args) {
        // Initialized final locals across all 8 primitive types.
        final boolean fBool = true;
        final byte fByte = 12;
        final short fShort = 345;
        final char fChar = 'Z';
        final int fInt = 42;
        final long fLong = 1_000_000_000_000L;
        final float fFloat = 1.5f;
        final double fDouble = 2.25;

        // Mandatory stores for final constants across all store families before a dynamic branch.
        int dyn = 5;
        int afterBranch;
        if (dyn > 0) {
            afterBranch = fInt + 1;
        } else {
            afterBranch = 0;
        }
        System.out.println(afterBranch);
        System.out.println(fBool);
        System.out.println(fByte);
        System.out.println(fShort);
        System.out.println(fChar);
        System.out.println(fInt);
        System.out.println(fLong);
        System.out.println(fFloat);
        System.out.println(fDouble);

        // Cross-type constant initializers fold in their declared type.
        final long LW = 1;
        final double DW = 1;
        final float FW = 1;
        System.out.println(LW << 40);
        System.out.println(DW / 2);
        System.out.println(FW / 2);

        // Mixed initialized and blank final declarators.
        final int ma = 1, mb;
        mb = ma + 9;
        System.out.println(ma);
        System.out.println(mb);

        // Blank final assigned in both if/else arms, in ?: arms, and via parenthesized target.
        final int bfIf;
        if (dyn > 3) {
            bfIf = 100;
        } else {
            bfIf = 200;
        }
        System.out.println(bfIf);

        final int bfCond;
        int rCond = (dyn > 3) ? (bfCond = 300) : (bfCond = 400);
        System.out.println(rCond);
        System.out.println(bfCond);

        final int bfParen;
        (bfParen) = 500;
        System.out.println(bfParen);

        // Blank final dead-arm vacuous DU.
        final int dx;
        dx = 1;
        if (false) {
            dx = 2;
        }
        System.out.println(dx);

        final int dy;
        if (false) {
            dy++;
        }
        final int dz;
        if (false) {
            dz += 1;
        }
        final int dw;
        if (false) {
            dw = 1;
            if (false) {
                dw = 2;
            }
        }

        // JLS 4.12.4 / 15.29 constant variables in narrowing, DA, and ?: overload selection.
        final int C = 10, D = C + 5;
        byte narrowed = D;
        final byte B = 1;
        byte plusByte = +B;
        final boolean F = true;
        int u;
        if (F) {
            u = 77;
        }
        System.out.println(narrowed);
        System.out.println(plusByte);
        System.out.println(u);

        final int K = 66;
        boolean ct = true, cf = false;
        System.out.println(ct ? 'A' : K);
        System.out.println(cf ? 'A' : K);
    }
}
