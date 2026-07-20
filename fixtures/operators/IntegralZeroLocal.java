// Regression: a constant-zero divisor remains valid when the left operand is a local.
public class IntegralZeroLocal {
    public static void main(String[] args) {
        int narrow = 7;
        long wide = 9L;
        int quotient = narrow / (1 - 1);
        long remainder = wide % 0L;
    }
}
