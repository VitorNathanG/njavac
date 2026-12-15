// Regression: a boolean cast consumes its operand as a value before an enclosing
// logical or `if` consumer; deciding shortcuts and repeated casts must preserve
// branches and values instead of folding through the cast.
public class BoolCastBoundary {
    public static void main(String[] args) {
        int x = 1;
        boolean p = x > 0;
        boolean q = x > 1;

        boolean d1 = (boolean) p;                              // bare
        boolean d2 = (boolean) (true || p);                    // materialized shortcut
        boolean c1 = ((boolean) (true || p)) && q;             // cast value then outer test
        boolean c2 = ((boolean) (false && p)) || q;            // opposite verdict
        boolean c3 = ((boolean) (!(true || p))) || q;          // negated shortcut
        boolean c4 = ((boolean) ((!(true || p)))) || q;        // grouping then cast
        boolean c5 = ((boolean) (boolean) (true || p)) && q;   // repeated cast
        boolean c6 = ((boolean) !p) && q;                      // live negation
        boolean c7 = ((boolean) !!p) && q;                     // repeated negation

        if ((boolean) (false && p)) {
            x++;
        } else {
            x--;
        }
    }
}
