// Regression: pending source positions are independent from grouping and value
// materialization for code-free false negated shortcuts at the end of a then arm.
public class BoolPositionItem {
    public static void main(String[] args) {
        int x = 0;
        boolean p = x > 0;

        if (x == 0) {
            if (!(true || p)) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if ((!(true || p))) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if (!(true || (1L >>> 1L) > 0L)) {
            }
        } else {
            x++;
        }

        if ((!(true || p))) {
        }
        x++;
    }
}
