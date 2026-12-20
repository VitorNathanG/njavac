// Non-short-circuit boolean OR must evaluate an abrupt right operand at runtime.
public class BitwiseOrDivZero {
    public static void main(String[] args) {
        boolean b = true | 1 / 0 == 0;
        System.out.println(b);
    }
}
