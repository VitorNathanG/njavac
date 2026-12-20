// Short-circuit definite assignment and non-constant boolean cast lowering
// across branch, empty-else, and live-stack contexts.
public class DefiniteShortCircuitPaths {
    public static void main(String[] args) {
        boolean value;
        boolean runtime = true;
        if (false && value) {
            System.out.println(1);
        } else {
            System.out.println(-1);
        }
        if (true || value) {
            System.out.println(2);
        } else {
            System.out.println(-2);
        }
        if (runtime && false && value) {
            System.out.println(3);
        } else {
            System.out.println(-3);
        }
        if (runtime || true || value) {
            System.out.println(4);
        } else {
            System.out.println(-4);
        }
        if ((runtime || true) || value) {
            System.out.println(5);
        } else {
            System.out.println(-5);
        }
        if ((boolean) (true || value)) {
            System.out.println(10);
        } else {
            System.out.println(-10);
        }
        if ((boolean) (false && value)) {
            System.out.println(11);
        } else {
            System.out.println(-11);
        }

        value = true;
        boolean mask = true;
        boolean andValue = false && value;
        boolean orValue = true || value;
        System.out.println(andValue);
        System.out.println(orValue);

        if ((boolean) true) {
            System.out.println(12);
        } else {
            System.out.println(-12);
        }
        if ((boolean) false) {
            System.out.println(13);
        } else {
            System.out.println(-13);
        }

        // runtime = true
        if ((boolean) (runtime && false) && value) {
            System.out.println(20);
        } else {
            System.out.println(-20);
        }
        if ((boolean) (runtime && false)) {
            System.out.println(21);
        } else {
            System.out.println(-21);
        }
        if ((boolean) (runtime && false)) {
            System.out.println(22);
        }
        if ((boolean) (runtime && false)) {
            System.out.println(23);
        } else {
        }
        if (!((boolean) (runtime && false))) {
            System.out.println(24);
        } else {
            System.out.println(-24);
        }
        if ((boolean) (runtime || true)) {
            System.out.println(25);
        } else {
            System.out.println(-25);
        }
        if ((boolean) (true || runtime)) {
            System.out.println(26);
        } else {
            System.out.println(-26);
        }
        if ((boolean) (false && runtime)) {
            System.out.println(27);
        } else {
            System.out.println(-27);
        }
        if ((boolean) (true || (1 / 0 == 0))) {
            System.out.println(28);
        } else {
            System.out.println(-28);
        }
        if ((boolean) runtime) {
            System.out.println(29);
        } else {
            System.out.println(-29);
        }
        if (!((boolean) runtime)) {
            System.out.println(30);
        } else {
            System.out.println(-30);
        }
        if ((boolean) (runtime && value)) {
            System.out.println(31);
        } else {
            System.out.println(-31);
        }
        System.out.println((boolean) (runtime && false));
        System.out.println(!((boolean) (runtime && false)));
        System.out.println((boolean) (runtime || true));
        System.out.println((boolean) (true || runtime));
        System.out.println((boolean) (false && runtime));
        System.out.println((boolean) (true || (1 / 0 == 0)));
        System.out.println((boolean) true);
        System.out.println((boolean) false);
        System.out.println(mask & (boolean) (runtime && false));
        System.out.println(mask & !((boolean) (runtime && false)));
        System.out.println(mask & (boolean) (runtime || true));
        System.out.println(mask & (boolean) (runtime && value));

        // runtime = false
        runtime = false;
        if ((boolean) (runtime && false) && value) {
            System.out.println(40);
        } else {
            System.out.println(-40);
        }
        if ((boolean) (runtime && false)) {
            System.out.println(41);
        } else {
            System.out.println(-41);
        }
        if (!((boolean) (runtime && false))) {
            System.out.println(42);
        } else {
            System.out.println(-42);
        }
        if ((boolean) (runtime || true)) {
            System.out.println(43);
        } else {
            System.out.println(-43);
        }
        if ((boolean) (true || runtime)) {
            System.out.println(44);
        } else {
            System.out.println(-44);
        }
        if ((boolean) (false && runtime)) {
            System.out.println(45);
        } else {
            System.out.println(-45);
        }
        if ((boolean) runtime) {
            System.out.println(46);
        } else {
            System.out.println(-46);
        }
        if (!((boolean) runtime)) {
            System.out.println(47);
        } else {
            System.out.println(-47);
        }
        if ((boolean) (runtime && value)) {
            System.out.println(48);
        } else {
            System.out.println(-48);
        }
        System.out.println((boolean) (runtime && false));
        System.out.println(!((boolean) (runtime && false)));
        System.out.println((boolean) (runtime || true));
        System.out.println(mask & (boolean) (runtime && false));
        System.out.println(mask & !((boolean) (runtime && false)));
        System.out.println(mask & (boolean) (runtime || true));
        System.out.println(mask & (boolean) (runtime && value));
    }
}
