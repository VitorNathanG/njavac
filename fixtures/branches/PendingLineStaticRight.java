// Regression: a shortcut prefix followed by a code-free static right operand
// preserves source-position provenance for a later `!`. Fuzzer-found Fuzz0638056.
public class PendingLineStaticRight {
    public static void main(String[] args) {
        int x = 0;
        boolean p = x > 0;

        if (x == 0) {
            if (!((true || p) && true)) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if (!((false && p) || true)) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if (!!((true || p) && false)) {
            }
        } else {
            x++;
        }

        if (x == 0) {
            if (!!((false && p) || false)) {
            }
        } else {
            x++;
        }
    }
}
