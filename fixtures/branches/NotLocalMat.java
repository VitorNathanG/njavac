// Regression: materializing the negation of a boolean local. A bare local loaded
// for a condition can reuse its pending `ifne`, but `!p` inverts the value while
// the loaded bits remain `p`, so negation must materialize instead of reusing it.
// Fuzzer-found (Fuzz0000356).
public class NotLocalMat {
    public static void main(String[] args) {
        int x = 5;
        boolean p = x > 3;       // boolean local from a comparison
        boolean a = !p;          // materialized negation
        boolean b = !!p;         // materialized double negation
        boolean c = true && p;   // bare right operand
        boolean d = p;           // plain copy
        System.out.println(a);
        System.out.println(b);
        System.out.println(c);
        System.out.println(d);
    }
}
