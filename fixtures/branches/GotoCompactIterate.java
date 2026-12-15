// Regression: goto compaction iterates to a fixpoint for deeper nested
// constant-short-circuit chains.
public class GotoCompactIterate {
    public static void main(String[] args) {
        int v1 = 5;
        int vb = (byte) v1;
        if ((((!((vb > 32766) || false)) || false) || false) || false) { v1++; }
        v1++;
    }
}
