// Negated short-circuit chains, boolean casts, bitwise value-boolean merges,
// and dead shift operands over initialized locals.
public class LogicalGroupingCasts {
    public static void main(String[] args) {
        int x = 1;
        boolean p = x > 0;
        boolean q = x > 1;

        // Negated shortcuts, runtime-prefix merges, bitwise leaves, and dead shifts.
        System.out.println((!(true || p)) || q);
        System.out.println((!((x > 0) && false)) || p);
        System.out.println((!!(true || p)) && q);
        System.out.println((!(true || p)) || (p & q));
        System.out.println((!(true || p)) || (p ^ q));
        System.out.println((false && (!(true || p))) || q);
        System.out.println(true || ((!(true || p)) || q));
        System.out.println((!(false && (1L >>> 1L) > 0L)) && q);
        System.out.println((!(true || (1L >>> 1L) > 0L)) || (p & q));

        // Boolean casts over bare, shortcut, negated, and repeated-cast operands.
        System.out.println((boolean) p);
        System.out.println((boolean) (true || p));
        System.out.println(((boolean) (true || p)) && q);
        System.out.println(((boolean) (false && p)) || q);
        System.out.println(((boolean) (!(true || p))) || q);
        System.out.println(((boolean) (boolean) (true || p)) && q);
        System.out.println(((boolean) !p) && q);
        System.out.println(((boolean) !!p) && q);

        // Value-boolean bitwise merge chains with mismatched outer operands.
        boolean a = p & p;
        boolean b = q & q;
        System.out.println(((b || true) && true) && p);
        System.out.println(((a || true) && true) && q);

        // Control-flow consumers.
        if ((!(true || p)) || p) {
            System.out.println("t");
        } else {
            System.out.println("f");
        }
        if ((boolean) (false && p)) {
            x++;
        } else {
            x--;
        }
        System.out.println(x);

        // Flipped operand pairs so every non-constant form prints both outcomes.
        p = false;
        q = true;
        System.out.println((!(true || p)) || q);
        System.out.println((!!(true || p)) && q);
        System.out.println((false && (!(true || p))) || q);
        System.out.println((!(false && (1L >>> 1L) > 0L)) && q);
        System.out.println((boolean) p);
        System.out.println(((boolean) (true || p)) && q);
        System.out.println(((boolean) (false && p)) || q);
        System.out.println(((boolean) (!(true || p))) || q);
        System.out.println(((boolean) (boolean) (true || p)) && q);
        System.out.println(((boolean) !p) && q);
        if ((!(true || p)) || p) {
            System.out.println("t");
        } else {
            System.out.println("f");
        }

        p = true;
        q = true;
        System.out.println((!(true || p)) || (p & q));
        System.out.println((!(true || p)) || (p ^ q));
        System.out.println((!(true || (1L >>> 1L) > 0L)) || (p & q));
        System.out.println(((boolean) !!p) && q);
    }
}
