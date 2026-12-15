// Regression: goto compaction removes only unreachable or fall-through gotos and
// keeps the live skip-else branch.
public class GotoCompactKeepElse {
    public static void main(String[] args) {
        int v1 = 5;
        int vb = (byte) v1;
        if ((!((vb > 32766) || false)) || false) { v1++; } else { v1--; }
        v1++;
    }
}
