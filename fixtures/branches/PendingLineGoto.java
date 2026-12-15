// Regression: a static-false negated shortcut at the end of a then-arm emits no
// code, but its source line still belongs on the outer skip-else goto.
public class PendingLineGoto {
    public static void main(String[] args) {
        int x = 0;
        if (x == 0) {
            if (!(true || x > 0)) {
            }
        } else {
            x++;
        }
    }
}
