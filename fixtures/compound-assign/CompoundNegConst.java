// Regression: compound assignment of a negative constant on narrowing targets.
// char/short/byte targets apply the effective delta with Java narrowing semantics;
// long/float/double targets keep their raw negative constants. Fuzzer-found.
public class CompoundNegConst {
    public static void main(String[] args) {
        char  c = 'a';  c -= -100;      // narrowing + negative delta
        short s = 1;    s -= -30000;    // narrowing + negative delta
        byte  b = 5;    b -= -100;      // narrowing + negative delta
        char  d = 'a';  d += -50;       // negative delta via +=
        char  e = 'a';  e -= -40000;    // negative delta outside small constant range
        long  lg = 5;   lg -= -5L;      // long target keeps its raw negative constant
        double db = 5;  db -= -2.0;     // double target keeps its raw negative constant
    }
}
