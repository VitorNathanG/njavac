// Regression: an active pending source position used as an ungrouped logical left
// operand becomes latent; grouping preserves it through the wrapper. Fuzzer-found
// Fuzz0622324.
public class PendingLineLogicalLeft {
    public static void main(String[] args) {
        int x = 0;
        boolean p = x > 0;

        if (x == 0) {
            if (!(true || p) || false) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if ((!(true || p)) || false) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if (!(!(false && p) && true)) {
            }
        } else {
            x++;
        }
    }
}
