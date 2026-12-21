public class DoWhileLoops {
    public static void main(String[] args) {
        int dc = 0;
        int dcSum = 0;
        do {
            dc++;
            if (dc == 1) {
                long tmp = 1L;
                if (tmp > 0L) {}
                continue;
            } else if (dc < 4) {
                dcSum += dc;
                continue;
            } else {
                break;
            }
        } while (dc < 10);
        System.out.println(dc);
        System.out.println(dcSum);

        int x;
        do {
            x = 42;
        } while (false);
        System.out.println(x);

        int i = 0;
        int sum = 0;
        do {
            sum += i + 1;
            i++;
        } while (i < 5);
        System.out.println(sum);

        int k = 0;
        int next;
        do {
            k++;
            if (k < 3) {
                next = k * 2;
                continue;
            }
            next = 10;
        } while (next < 10);
        System.out.println(k);
        System.out.println(next);

        boolean c = true;
        do {
            if (c) {
                continue;
            }
            while (true) {}
        } while (false);
        System.out.println(1);

        do {
            System.out.println(1);
            break;
        } while (1 / 0 == 0 && c);

        int afHits = 0;
        do {
            afHits += 10;
        } while ((++afHits) > 0 && false);
        System.out.println(afHits);

        int atHits = 0;
        int atSum = 0;
        do {
            atSum += atHits + 1;
            if (atHits == 3) {
                break;
            }
        } while ((++atHits) < 0 || true);
        System.out.println(atHits);
        System.out.println(atSum);

        int m = 0;
        int snap;
        int snapSum = 0;
        do {
            m++;
        } while ((snap = m * 5) < 15 && (snapSum += snap) > 0);
        System.out.println(snap);
        System.out.println(snapSum);

        int d = 0;
        int dr = 0;
        do {
            d++;
        } while (d < 5 && (dr += d) < 6);
        System.out.println(d);
        System.out.println(dr);

        final int f1;
        do {
            f1 = 7;
        } while (false);
        System.out.println(f1);

        final int f2;
        do {
            f2 = 9;
            break;
        } while (true);
        System.out.println(f2);
    }
}
