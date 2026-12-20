// Unparenthesized abrupt left operand of && must throw at runtime even when the right operand is false.
public class ShortCircuitLeftDivZero {
    public static void main(String[] args) {
        boolean b = 1 / 0 == 0 && false;
        System.out.println(b);
    }
}
