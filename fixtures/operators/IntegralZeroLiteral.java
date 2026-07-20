// Regression: literal integral division and remainder by zero emit runtime operations.
public class IntegralZeroLiteral {
    public static void main(String[] args) {
        int quotient = 1 / 0;
        long remainder = 1L % 0L;
    }
}
