public class DivergingControlForms {
    public static void main(String[] args) {
        int k = 0;
        int hits = 0;
        boolean r = false;
        if (!r && k == 0) {
            while ((++hits) < 0 || true) {
                System.out.println(hits);
                if (hits == 3) {
                    System.out.println(1 / (hits - 3));
                }
            }
            System.out.println(999_999);
        } else if (k == 1) {
            if (true) {
                while (true) {}
            }
        } else if (k == 2) {
            if (true) {
                while (true) {}
            }
            System.out.println(999_999);
        } else if (k == 3) {
            if (false) {} else {
                while (true) {}
            }
            System.out.println(999_999);
        } else if (k == 4) {
            while (true || r) {}
            System.out.println(999_999);
        } else if (k == 5) {
            for (;;) {}
        } else if (k == 6) {
            for (; (++hits) < 0 || true; ) {}
            System.out.println(999_999);
        } else if (k == 7) {
            do {
                hits++;
            } while (true);
        } else if (k == 8) {
            do {
                hits++;
            } while ((++hits) < 0 || true);
            System.out.println(999_999);
        } else if (k == 9) {
            L: {
                if (false) {
                    break L;
                }
                while (true) {}
            }
            System.out.println(999_999);
        } else {
            switch (k) {
                case 10:
                    while (true) {}
                default:
                    while (true) {}
            }
        }
    }
}
