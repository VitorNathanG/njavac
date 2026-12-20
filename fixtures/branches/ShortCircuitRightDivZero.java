// Unparenthesized abrupt right operand of && must throw at runtime when the left operand is true.
public class ShortCircuitRightDivZero {
    public static void main(String[] args) {
        boolean b = true && 1 / 0 == 0;
        System.out.println(b);
    }
}
