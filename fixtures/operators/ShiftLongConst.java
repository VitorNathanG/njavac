// Regression: constant folding and shift-distance lowering for shift expressions.
// The fixture covers folded constant shift siblings, runtime `long >>> long`
// shifts, and constant long shift distances that lower without a long-to-int
// conversion. Fuzzer-found (the tail: constant pool, attribute length, long data).
public class ShiftLongConst {
    public static void main(String[] args) {
        int x = 7;
        int y = x << 40L;                      // constant long shift distance with non-const left
        int z = 3;  z <<= 40L;                 // same on the compound-assign path
        long a = 127L >>> 62L;                 // runtime long>>>long shift
        long b = 9223372036854775807L >>> 1L;  // runtime long>>>long shift, large value
        long c = 5L << -2L;                    // folds constant long<<long
        long d = 127L >> 3L;                   // folds constant long>>long
        long e = 127L >>> 4;                   // folds constant long>>>int
        int  f = 10 >>> 40L;                   // folds constant int>>>long
    }
}
