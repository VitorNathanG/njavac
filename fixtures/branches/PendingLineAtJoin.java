// Regression: a code-free false nested `if` at a live branch target must not
// attach its source line to the enclosing skip-else goto. Fuzzer-found Fuzz0154411.
public class PendingLineAtJoin {
    public static void main(String[] args) {
        int x = 0;
        boolean p = x > 0;
        if (x == 0) {
            if (x == 1) {
                x++;
            }
            if (!(true || p)) {
            }
        } else {
            x--;
        }
    }
}
