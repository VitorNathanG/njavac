public class SwitchIntegral {
    public static void main(String[] args) {
        // Dense contiguous and single-hole negative-to-positive tableswitches.
        for (int v = 0; v <= 3; v++) {
            switch (v) {
                case 0:
                    System.out.println(100);
                    break;
                case 1:
                    System.out.println(101);
                    break;
                case 2:
                    System.out.println(102);
                    break;
                default:
                    System.out.println(109);
                    break;
            }
        }

        for (int v = -3; v <= 2; v++) {
            switch (v) {
                case -2:
                    System.out.println(200);
                    break;
                case 0:
                    System.out.println(202);
                    break;
                case 1:
                    System.out.println(203);
                    break;
                default:
                    System.out.println(209);
                    break;
            }
        }

        // Single-case and extreme int boundary tableswitches.
        int one = 7;
        switch (one) {
            case 7:
                System.out.println(301);
                break;
        }

        for (int i = 0; i < 3; i++) {
            int minSel = i == 0 ? -2147483648 : (i == 1 ? -2147483647 : 0);
            switch (minSel) {
                case -2147483648:
                    System.out.println(302);
                    break;
                case -2147483647:
                    System.out.println(303);
                    break;
            }
        }

        for (int i = 0; i < 3; i++) {
            int maxSel = i == 0 ? 2147483646 : (i == 1 ? 2147483647 : 0);
            switch (maxSel) {
                case 2147483646:
                    System.out.println(304);
                    break;
                case 2147483647:
                    System.out.println(305);
                    break;
            }
        }

        // Sparse lookupswitches with unsorted source labels, negative keys, and int extremes.
        for (int i = 0; i < 4; i++) {
            int sel = i == 0 ? 1000 : (i == 1 ? -500 : (i == 2 ? 42 : 99));
            switch (sel) {
                case 1000:
                    System.out.println(401);
                    break;
                case -500:
                    System.out.println(402);
                    break;
                case 42:
                    System.out.println(403);
                    break;
                default:
                    System.out.println(409);
                    break;
            }
        }

        for (int i = 0; i < 3; i++) {
            int ext = i == 0 ? -2147483648 : (i == 1 ? 0 : 2147483647);
            switch (ext) {
                case 2147483647:
                    System.out.println(411);
                    break;
                case -2147483648:
                    System.out.println(412);
                    break;
                case 0:
                    System.out.println(413);
                    break;
            }
        }

        // Zero-case switches, including side-effecting selector evaluation.
        int side = 10;
        switch (side) {}
        switch (side) {
            default:
                System.out.println(501);
                break;
        }
        switch (side++) {}
        System.out.println(side);

        // Byte, short, and char selectors covering signed/unsigned boundaries and char literals.
        for (int i = 0; i < 4; i++) {
            byte bs = i == 0 ? (byte) -128 : (i == 1 ? (byte) 65 : (i == 2 ? (byte) 127 : (byte) 0));
            switch (bs) {
                case -128:
                    System.out.println(601);
                    break;
                case 'A':
                    System.out.println(602);
                    break;
                case 127:
                    System.out.println(603);
                    break;
            }
        }

        for (int i = 0; i < 4; i++) {
            short ss = i == 0 ? (short) -32768 : (i == 1 ? (short) 65 : (i == 2 ? (short) 32767 : (short) 0));
            switch (ss) {
                case -32768:
                    System.out.println(611);
                    break;
                case 'A':
                    System.out.println(612);
                    break;
                case 32767:
                    System.out.println(613);
                    break;
            }
        }

        for (int i = 0; i < 5; i++) {
            char cs1 = i == 0 ? (char) 0 : (i == 1 ? 'A' : (i == 2 ? (char) 66 : (i == 3 ? '\uffff' : (char) 1)));
            switch (cs1) {
                case 0:
                    System.out.println(621);
                    break;
                case 'A':
                    System.out.println(622);
                    break;
                case (byte) 66:
                    System.out.println(623);
                    break;
                case '\uffff':
                    System.out.println(624);
                    break;
            }
        }

        char cs2 = '\uffff';
        switch (cs2) {
            case 65535:
                System.out.println(625);
                break;
        }

        // Complex constant ternary, comparison, and shift case expressions.
        final int A = 1;
        final int B = 4;
        final int C = 2;
        final int D = 8;
        final int E = 1;
        final int F = 9;
        int x = 5;
        int y = 3;
        for (int csel = 1; csel <= 4; csel++) {
            switch (csel) {
                case A < B ? 1 : 2:
                    boolean b = true ? x > y : false;
                    System.out.println(b);
                    break;
                case A < B && C < D ? D >> E : 9:
                    System.out.println(702);
                    break;
                case A < B >> 1 ? 3 : 4:
                    System.out.println(703);
                    break;
            }
        }

        for (int csel2 = 4; csel2 <= 9; csel2 += 5) {
            switch (csel2) {
                case A < B && C < D ? D >> (E) : 11:
                    System.out.println(704);
                    break;
                case A > B ? 10 : F:
                    System.out.println(705);
                    break;
            }
        }

        // Fallthrough, stacked labels, missing default, non-final default, and trailing empty groups.
        for (int sel = 1; sel <= 5; sel++) {
            int ft = sel;
            switch (sel) {
                case 1:
                case 2:
                    ft += 10;
                case 3:
                    ft += 20;
                    break;
                case 4:
                    ft += 40;
            }
            System.out.println(ft);
        }

        for (int i = 0; i < 3; i++) {
            int nfSel = i == 0 ? 99 : i;
            int nf = nfSel;
            switch (nfSel) {
                default:
                    nf += 1;
                case 1:
                    nf += 2;
                    break;
                case 2:
                    nf += 4;
                    break;
            }
            System.out.println(nf);
        }

        for (int i = 0; i < 2; i++) {
            int nfBreak;
            switch (i == 0 ? 99 : 1) {
                default:
                    nfBreak = 7;
                    break;
                case 1:
                    nfBreak = 8;
                    break;
            }
            System.out.println(nfBreak);
        }

        int divSel = 2;
        switch (divSel) {
            case 1:
                while (true) {}
            default:
        }
        System.out.println(801);

        int noDefDiv = 2;
        switch (noDefDiv) {
            case 1:
                while (true) {}
        }
        System.out.println(804);

        for (int emptyCaseSel = 1; emptyCaseSel <= 2; emptyCaseSel++) {
            switch (emptyCaseSel) {
                case 1:
                    System.out.println(802);
                    break;
                case 2:
            }
            System.out.println(803);
        }

        // Exhaustive switch definite assignment.
        for (int daSel = 0; daSel < 2; daSel++) {
            int assigned;
            switch (daSel) {
                case 0:
                    assigned = 10;
                    break;
                default:
                    assigned = 20;
                    break;
            }
            System.out.println(assigned);
        }

        // Shared switch-block local scope with a skipped category-2 local and blank-final reset.
        for (int holeSel = 1; holeSel <= 2; holeSel++) {
            switch (holeSel) {
                case 1:
                    long skipped = 10L;
                    System.out.println(skipped);
                    break;
                case 2:
                    int afterHole = 20;
                    if (afterHole > 0) {
                        afterHole += 1;
                    }
                    System.out.println(afterHole);
                    break;
            }
        }

        for (int k = 0; k < 2; k++) {
            switch (k) {
                case 0:
                    final int bf;
                    bf = 101;
                    System.out.println(bf);
                    break;
                case 1:
                    bf = 202;
                    System.out.println(bf);
                    break;
            }
        }

        // Nested switches distinguishing unlabeled vs labeled break.
        int nestOut = 0;
        OUT:
        switch (1) {
            case 1:
                switch (2) {
                    case 2:
                        nestOut += 10;
                        break;
                }
                nestOut += 1;
                switch (3) {
                    case 3:
                        nestOut += 100;
                        break OUT;
                }
                nestOut += 1000;
                break;
        }
        System.out.println(nestOut);

        // Switch nested inside for with non-empty update verifying break, break L, continue, and continue L.
        int loopTrace = 0;
        int updCount = 0;
        LOOP:
        for (int i = 0; i < 5; i++, updCount++) {
            switch (i) {
                case 0:
                    loopTrace += 1;
                    break;
                case 1:
                    loopTrace += 10;
                    continue;
                case 2:
                    loopTrace += 100;
                    continue LOOP;
                case 3:
                    loopTrace += 1000;
                    break LOOP;
            }
            loopTrace += 2;
        }
        System.out.println(loopTrace);
        System.out.println(updCount);

        // Exhaustive switch combining an earlier break with a falling-out default group.
        for (int i = 0; i < 2; i++) {
            int exVal;
            switch (i) {
                case 0:
                    exVal = 11;
                    break;
                default:
                    exVal = 22;
            }
            System.out.println(exVal);
        }

        // Switch selector assigning a previously uninitialized local read in both case and default.
        for (int i = 0; i < 2; i++) {
            int selVal;
            switch (selVal = i + 10) {
                case 10:
                    System.out.println(selVal + 1);
                    break;
                default:
                    System.out.println(selVal + 2);
                    break;
            }
        }

        // Non-breaking falling-through non-empty default switch ahead of a branch.
        for (int i = 0; i < 2; i++) {
            int fallDef = i + 1;
            switch (fallDef) {
                case 1:
                    fallDef += 10;
                default:
                    fallDef += 5;
            }
            System.out.println(fallDef > 10 ? fallDef : fallDef + 100);
        }
    }
}
