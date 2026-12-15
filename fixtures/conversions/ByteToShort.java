// Regression: byte->short conversion lowering and observable values.
// Java conversion semantics distinguish sub-int conversions even when numerically
// widening (byte->short); explicit and implicit conversions must preserve values.
// Fuzzer-found (Fuzz0000004: `short v4 = (short)((byte) aDouble)`).
public class ByteToShort {
    public static void main(String[] args) {
        byte b = 1;
        double d = 5.0;
        short s1 = b;                    // implicit byte->short widening
        short s2 = (short) b;            // explicit byte->short cast
        short s3 = (short) ((byte) d);   // double->byte->short conversion
        byte b2 = b;                     // byte->byte identity
        System.out.println(s1);
        System.out.println(s2);
        System.out.println(s3);
        System.out.println(b2);
    }
}
