public class ControlFlowJoins {
    public static void main(String[] args) {
        int a = 1;
        int b = 2;
        boolean t = true;
        boolean f = false;

        // Empty then arms (including Or fallthrough frame on goto) and short-circuit operands.
        if (t || f) {}
        if (t || f) {} else {
            System.out.println("wrong-empty-or");
        }
        if (t && f) {} else {
            System.out.println("empty-then-else");
        }
        if (f && (1 / 0 == 0)) {
            System.out.println("wrong-and");
        }
        if (t && t) {
            System.out.println("ok-and");
        }
        if (t || (1 / 0 == 0)) {
            System.out.println("ok-or");
        }

        // Physical category-2 local join at shared PC with higher live local.
        long lx;
        double dx;
        int y = 42;
        if (t) {
            lx = 99L;
            dx = 1.5;
            if (f) {}
        }
        System.out.println(y);

        // Non-constant shortcut equality inside short-circuit condition (both RHS polarities and outcomes).
        if (t && ((false && f) == (true || t))) {
            System.out.println("wrong-eq");
        } else {
            System.out.println("ok-eq");
        }
        if (t && ((true || t) == (false && f))) {
            System.out.println("wrong-eq-zero");
        } else {
            System.out.println("ok-eq-zero");
        }
        if (t && ((false && f) == (false && t))) {
            System.out.println("ok-eq-zero-true");
        } else {
            System.out.println("wrong-eq-zero-true");
        }

        // Definite assignment across nested right-hand Always flows.
        int daAnd;
        if (t && (f && false)) {} else {
            daAnd = 7;
        }
        System.out.println(daAnd);
        int daOr;
        if (f || (t || true)) {
            daOr = 8;
        }
        System.out.println(daOr);

        // Statically decided runtime conditions.
        if ((t || true) && false) {
            System.out.println("wrong-false");
        } else {
            System.out.println("ok-false");
        }
        if ((f && false) || true) {
            System.out.println("ok-true");
        } else {
            System.out.println("wrong-true");
        }

        // Non-taken runtime-exception else arm must not run on taken path.
        if (a < b) {
            System.out.println("ok-skip-else");
        } else {
            if ((1 / 0 == 0) && false) {}
        }
    }
}
