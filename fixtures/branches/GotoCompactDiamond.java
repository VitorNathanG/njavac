// Regression: goto compaction must keep reachable value-materialization gotos
// intact while removing dead short-circuit gotos.
public class GotoCompactDiamond {
    public static void main(String[] args) {
        int v1 = 5;
        int vb = (byte) v1;
        boolean r = (!((vb > 32766) || false)) || false;
        v1++;
    }
}
