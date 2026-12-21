public class WhileLoops {
    public static void main(String[] args) {
        int zero = 0;
        while (zero < 0) {
            zero = 99;
        }
        System.out.println(zero);

        int sum = 0;
        int i = 1;
        while (i <= 5) {
            sum += i;
            i++;
        }
        System.out.println(sum);

        int outer = 0;
        int pairs = 0;
        while (outer < 3) {
            int inner = 0;
            while (inner < 2) {
                pairs += (outer + 1) * 10 + (inner + 1);
                inner++;
            }
            outer++;
        }
        System.out.println(pairs);

        int down = 4;
        int downSum = 0;
        while (down-->0) {
            downSum += down + 1;
        }
        System.out.println(downSum);
        System.out.println(down);

        int k = 1;
        int t = -1;
        int acc = t;
        while (k < 5 && (t = k * 3) < 12) {
            acc += t;
            k++;
        }
        System.out.println(acc);
        System.out.println(t);

        int w = 0;
        int wt;
        int wtSum = 0;
        while ((wt = w * 2 + 1) < 7) {
            wtSum += wt;
            w++;
        }
        System.out.println(wt);
        System.out.println(wtSum);

        int wb = 0;
        int wbSum = 0;
        while (wb < 5) {
            wb++;
            wbSum += wb;
            if (wb == 3) {
                break;
            }
        }
        System.out.println(wb);
        System.out.println(wbSum);

        int lhsIdx = 0;
        int rhsSide = 1;
        while (lhsIdx < 2 && (rhsSide += lhsIdx + 10) > 0) {
            lhsIdx++;
        }
        System.out.println(lhsIdx);
        System.out.println(rhsSide);

        int hits = 0;
        while ((++hits) > 0 && false) {
            hits += 100;
        }
        System.out.println(hits);

        boolean flag = true;
        int untouched = 7;
        while (false && flag) {
            untouched = 8;
        }
        while (flag) {
            flag = false;
        }
        System.out.println(untouched);
        System.out.println(flag);

        int atHits = 0;
        int atSum = 0;
        while ((++atHits) < 0 || true) {
            if (atHits == 2) {
                continue;
            }
            atSum += atHits;
            if (atHits == 4) {
                break;
            }
        }
        System.out.println(atHits);
        System.out.println(atSum);

        int c = 0;
        int oddSum = 0;
        while (c < 6) {
            c++;
            if (c == 2 || c == 4 || c == 6) {
                continue;
            }
            oddSum += c;
        }
        System.out.println(oddSum);

        int x;
        while (true) {
            x = 42;
            break;
        }
        System.out.println(x);
    }
}
