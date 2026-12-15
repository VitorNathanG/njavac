// Regression: compound assignment with the i32::MIN delta corner.
// `x -= -2147483648` and `x += -2147483648` wrap modulo 2^32; delta normalization
// must preserve that result for int targets and narrowing byte targets, for both
// `+=` and `-=`. Fuzzer-found (Fuzz0001145).
public class MinDeltaCompound {
    public static void main(String[] args) {
        int  a = 0;  a -= -2147483648;   // wraps modulo 2^32
        int  b = 0;  b += -2147483648;   // wraps modulo 2^32 (isub even for +=)
        byte c = 0;  c -= -2147483648;   // wraps modulo 2^32; i2b
        byte d = 0;  d += -2147483648;   // wraps modulo 2^32; i2b
    }
}
