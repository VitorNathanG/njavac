public class ScopesSlotReuse {
    static int n;

    static boolean more() {
        return ++n % 4 != 0;
    }

    // A loop stores a value of another type in the slot of a local that is gone.
    static void loopsAfterScopes() {
        {
            int a = 1;
            System.out.println(a);
        }
        do {
            long t = 5_000_000_000L + n;
            System.out.println(t);
        } while (more());
        {
            String a = "gone";
            System.out.println(a);
        }
        double u;
        do {
            u = n + 0.5;
            System.out.println(u);
        } while (more());
        {
            long a = 7L;
            System.out.println(a);
        }
        for (int i = 0, j = 10; more(); i++, j--) {
            System.out.println(i + j * 2);
        }
        for (int i = 3; more() && false; ) {
        }
        long last = 9L;
        while (more()) {
            last *= 3;
        }
        System.out.println(last);
    }

    // `break` and `continue` leave scopes whose slots the next loop uses.
    static void jumpsOutOfScopes() {
        while (true) {
            int a = n++;
            if (a % 5 == 0) {
                break;
            }
        }
        do {
            long t = n;
            System.out.println(t);
        } while (more());
        do {
            String s = "s" + n;
            if (more()) {
                System.out.println(s);
                continue;
            } else {
                break;
            }
        } while (true);
        for (long i = 0; i < 6; i += 2) {
            int half = (int) i / 2;
            if (half == 1) {
                continue;
            }
            System.out.println(half);
        }
        outer:
        for (int i = 0; i < 3; i++) {
            for (long j = 0; j < 3; j++) {
                if (j == i) {
                    continue outer;
                }
                System.out.println(i + j);
            }
        }
    }

    static void switches(String s) {
        int unassigned;
        switch (s) {
            case "Aa":
                int i = 1;
                System.out.println(i);
                break;
            case "BB":
                String inner = s + "!";
                switch (inner) {
                    case "BB!":
                        double d = 2.5;
                        System.out.println(d);
                    default:
                        long l = 3L;
                        System.out.println(l);
                }
                break;
            case "dead":
                if (true) {
                    break;
                }
                int late = 4;
            default:
                late = 6;
                for (i = 0; i < 2; i++) {
                    long square = (long) i * i;
                    System.out.println(square + late);
                }
        }
        unassigned = s.length();
        System.out.println(unassigned);
    }

    static void initializers() {
        int x = (x = 4) + x;
        System.out.println(x);
        long y = (y = n) + (more() ? y : -y);
        System.out.println(y);
        boolean both = more() && (x = 5) > 0 || (x = 6) < 0;
        System.out.println(both + " " + x);
    }

    int sum;

    {
        long t = 40L;
        if (more()) {
            sum += (int) t;
        }
    }

    ScopesSlotReuse(double d, int i) {
        String text = "t" + i;
        sum += (int) d + text.length();
    }

    {
        int t = 2;
        while (more()) {
            sum += t;
        }
    }

    ScopesSlotReuse() {
        int extra = 100;
        sum += extra;
    }

    public static void main(String[] args) {
        loopsAfterScopes();
        jumpsOutOfScopes();
        switches("Aa");
        switches("BB");
        switches("dead");
        switches("other");
        initializers();
        System.out.println(new ScopesSlotReuse(3.75, 12).sum);
        System.out.println(new ScopesSlotReuse().sum);
    }
}
