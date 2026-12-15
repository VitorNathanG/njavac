// Regression: a materialized boolean value landing on a control-flow merge must
// use the true/false diamond instead of reusing the stack fast path. `(a || true)
// && true` has a live value-boolean on the left whose residual jump resolves at a
// merge before the final load. Fuzzer-found (Fuzz0002248).
public class BoolMatMerge {
    public static void main(String[] args) {
        int x = 5;
        boolean v1 = x > 0;
        boolean a = v1 & v1;                       // a value-boolean (bitwise), not a compare
        boolean r = ((a || true) && true) && v1;   // diamond: a's residual jump merges before v1
    }
}
