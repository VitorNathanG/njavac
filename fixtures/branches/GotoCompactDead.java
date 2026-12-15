// Regression: compacting unreachable and fall-through gotos must preserve the
// control-flow merge and verifier frames for nested constant short-circuits.
// Fuzzer-found (Fuzz0000073).
public class GotoCompactDead {
    public static void main(String[] args) {
        int v1 = 5;
        int vb = (byte) v1;
        if ((!((vb > 32766) || false)) || false) { v1++; }
        v1++;
    }
}
