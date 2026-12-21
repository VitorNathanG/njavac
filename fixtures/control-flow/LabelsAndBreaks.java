public class LabelsAndBreaks {
    public static void main(String[] args) {
        boolean c = true;
        if (c) {
            L: {
                long a = 1L;
                if (a > 0L) {}
                break L;
            }
        }

        int x;
        L1: {
            if (c) {
                x = 1;
                break L1;
            }
            x = 2;
        }
        System.out.println(x);

        boolean f = false;
        int y;
        L2: {
            if (f) {
                y = 3;
                break L2;
            }
            y = 4;
        }
        System.out.println(y);

        ifLbl:
        if (c) {
            System.out.println(11);
            if (c) {
                break ifLbl;
            }
            System.out.println(999);
        }
        System.out.println(12);

        int ch = 0;
        int chSum = 0;
        C1:
        C2:
        while (ch < 5) {
            ch++;
            if (ch == 2) {
                continue C2;
            }
            chSum += ch;
            if (ch == 4) {
                break C1;
            }
        }
        System.out.println(ch);
        System.out.println(chSum);

        int lfSum = 0;
        LF:
        for (int i = 0; i < 4; i++) {
            for (int j = 0; j < 4; j++) {
                if (j == 1) {
                    lfSum += i * 10 + j;
                    continue LF;
                }
                if (i == 3 && j == 0) {
                    break LF;
                }
            }
        }
        System.out.println(lfSum);

        int ld = 0;
        int ldSum = 0;
        LD:
        do {
            ld++;
            if (ld == 2) {
                continue LD;
            }
            ldSum += ld;
            if (ld == 4) {
                break LD;
            }
        } while (ld < 10);
        System.out.println(ld);
        System.out.println(ldSum);

        long multiSum = 0L;
        OUTER:
        for (int i = 0; i < 3; i++) {
            long lv = (i + 1) * 100L;
            {
                double dv = i + 1.5;
                for (int j = 0; j < 3; j++) {
                    int iv = j + 1;
                    if (i == 1 && j == 1) {
                        multiSum += lv * 2L + (long) dv + iv;
                        continue OUTER;
                    }
                    if (i == 2 && j == 1) {
                        multiSum += lv * 3L + (long) dv + iv;
                        break OUTER;
                    }
                    multiSum += lv + (long) dv + iv;
                }
            }
        }
        {
            double reuseD = 3.25;
            long reuseL = 77L;
            int reuseI = 5;
            System.out.println(multiSum);
            System.out.println(reuseD);
            System.out.println(reuseL + reuseI);
        }

        REUSE: {
            System.out.println(21);
            break REUSE;
        }
        REUSE: {
            System.out.println(22);
            break REUSE;
        }

        int same = 55;
        same: {
            int copy = same + 1;
            System.out.println(copy);
            break same;
        }

        int lb = 0;
        while (lb < 4) {
            lb++;
            INNER: {
                if (lb == 2) {
                    break;
                }
            }
        }
        System.out.println(lb);

        int lc = 0;
        int lcSum = 0;
        while (lc < 4) {
            lc++;
            INNER_CONT: {
                if (lc == 2) {
                    continue;
                }
            }
            lcSum += lc;
        }
        System.out.println(lcSum);

        int nestedCont = 0;
        OUT_C:
        for (int i = 0; i < 3; i++) {
            IN_C:
            for (int j = 0; j < 3; j++) {
                if (j == 0) {
                    nestedCont += (i + 1) * 10;
                    continue IN_C;
                }
                if (i == 1 && j == 1) {
                    nestedCont += 5;
                    continue OUT_C;
                }
                nestedCont += i + j + 1;
            }
            nestedCont += 100;
        }
        System.out.println(nestedCont);

        for (int i = 0; i < 2; i++) {
            int nestedBlk = 1;
            OUT_B: {
                IN_B: {
                    if (i == 0) {
                        nestedBlk += 2;
                        break IN_B;
                    }
                    nestedBlk += 4;
                    break OUT_B;
                }
                nestedBlk += 10;
            }
            System.out.println(nestedBlk);
        }

        UNB:
        System.out.println(31);
        UNB2:
        ;
        int afterUnb = same > 0 ? 32 : 33;
        System.out.println(afterUnb);
    }
}
