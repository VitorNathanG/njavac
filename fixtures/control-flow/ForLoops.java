public class ForLoops {
    public static void main(String[] args) {
        boolean c = true;
        if (c) {
            for (long i = 0L; i < 3L; i++) {}
        }
        System.out.println(c);

        int contSum = 0;
        for (int i = 0; i < 4; i++) {
            if (i == 0) {
                long tmp = 1L;
                if (tmp > 0L) {}
                continue;
            } else if (i < 3) {
                contSum += i;
                continue;
            } else {
                break;
            }
        }
        System.out.println(contSum);

        int none = 0;
        for (; none < 3; none++) {}
        System.out.println(none);

        int multi = 0;
        for (final int step = 2, limit = 6; multi < limit; multi += step) {}
        System.out.println(multi);

        int a;
        int b;
        for (a = 1, b = a + 9, System.out.println(a + b); a < 3; a++, b += a) {
            System.out.println(a * 100 + b);
        }
        System.out.println(b);

        int omitted = 0;
        int omittedDa;
        for (int k = 0; ; k++) {
            omitted += k + 1;
            if (k == 3) {
                omittedDa = omitted + 1;
                break;
            }
        }
        System.out.println(omitted);
        System.out.println(omittedDa);

        int s1 = 0;
        for (int i = 0; i < 4; i++) {
            s1 += i + 1;
        }
        long s2 = 0L;
        for (long i = 10L; i < 13L; i++) {
            s2 += i;
        }
        System.out.println(s1);
        System.out.println(s2);

        int updSum = 0;
        int delta;
        for (int i = 0; i < 4; i++, updSum += delta) {
            if (i == 0 || i == 2) {
                delta = 10;
                continue;
            }
            delta = 1;
        }
        System.out.println(updSum);

        int bcHits = 0;
        for (int i = 0; i < 5; i++) {
            bcHits++;
            if (i == 2) {
                break;
            } else {
                continue;
            }
        }
        System.out.println(bcHits);

        int atHits = 0;
        int atAcc = 0;
        for (int i = 0; (++atHits) < 0 || true; i++) {
            atAcc += i + 1;
            if (i == 3) {
                break;
            }
        }
        System.out.println(atHits);
        System.out.println(atAcc);

        int afHits = 0;
        for (int i = 2; (afHits += i) > 0 && false; i++) {
            afHits += 100;
        }
        System.out.println(afHits);

        int cfInit;
        for (cfInit = 5; false && c; cfInit++) {
            cfInit = 99;
        }
        System.out.println(cfInit);

        for (int i = 0; i < 10; i = (i < 5 ? 1 : 2)) {
            System.out.println(i);
            break;
        }

        int tcSum = 0;
        for (int x = c ? 1 : 2; x < 5; x++) {
            tcSum += x;
        }
        System.out.println(tcSum);

        int unbraced = 0;
        for (int i = 0; i < 4; i++)
            unbraced += i + 1;
        System.out.println(unbraced);

        int divergeThen = 0;
        for (int i = 0; i < 4; i++) {
            if (i == 2) {
                break;
            } else {
                divergeThen += i + 1;
            }
            divergeThen += 10;
        }
        System.out.println(divergeThen);

        int divergeElse = 0;
        for (int i = 0; i < 4; i++) {
            if (i < 3) {
                divergeElse += i + 1;
            } else {
                break;
            }
            divergeElse += 10;
        }
        System.out.println(divergeElse);

        int ft;
        int ftSum = 0;
        for (int i = 0; (ft = i * 2 + 1) < 7; i++) {
            ftSum += ft;
        }
        System.out.println(ft);
        System.out.println(ftSum);

        int brUpd = 0;
        for (int i = 0; i < 5; i += (i < 2 ? 1 : 2)) {
            brUpd += i + 1;
        }
        System.out.println(brUpd);

        int contUpd = 0;
        for (int i = 0; i < 5; i += (i < 2 ? 1 : 2)) {
            contUpd += i + 1;
            continue;
        }
        System.out.println(contUpd);

        int nestedContInner = 0;
        int nestedContOuter = 0;
        for (int i = 2; i <= 4; i++) {
            for (int j = 1; j <= 3; j++) {
                if (j == 2) {
                    continue;
                }
                nestedContInner += i * 10 + j;
            }
            nestedContOuter += i;
        }
        System.out.println(nestedContInner);
        System.out.println(nestedContOuter);

        int nestedBreakInner = 0;
        int nestedBreakOuter = 0;
        for (int i = 2; i <= 4; i++) {
            for (int j = 1; j <= 3; j++) {
                if (j == 2) {
                    break;
                }
                nestedBreakInner += i * 10 + j;
            }
            nestedBreakOuter += i;
        }
        System.out.println(nestedBreakInner);
        System.out.println(nestedBreakOuter);
    }
}
