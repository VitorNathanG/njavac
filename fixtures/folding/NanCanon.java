// Regression: NaN canonicalization in emitted float/double constants.
// Folding a NaN through negation or remainder preserves raw NaN payload bits, but
// class-file constants must use canonical NaN bit patterns. Negative zero must
// remain distinct from NaN.
public class NanCanon {
    public static void main(String[] args) {
        float f0 = -(0.0f / 0.0f);   // -NaN via negation
        double d0 = -(10.0 % 0.0);   // -NaN via remainder then negation
        float f1 = -0.0f;            // NOT a NaN: canonicalization must leave it alone
        double d1 = -0.0;            // same, double
    }
}
