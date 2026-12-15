// Regression: boolean value operations and casts over non-strict shortcuts keep
// their Java result when evaluated on a live operand stack.
public class BooleanShortcutBitwise {
    public static void main(String[] args) {
        boolean value = false;
        if ((true || value) ^ false) {
            System.out.println("then");
        }
        if ((true || value) == false) {
            System.out.println("equality");
        }
        boolean result = (false && value) | true;
        System.out.println(result);
        boolean castResidual = ((boolean) (true || value) || false) ^ true || value;
        System.out.println(castResidual);
        System.out.println(true || value);
        result = false ^ (true || value);
        result ^= true || value;
        if (false == (true || value)) {
            System.out.println("live stack");
        }
        System.out.println(false || (boolean) (true || value));
        System.out.println(true && value);
        System.out.println(false || ((true || value) ^ false));
        if (value ^ false) {
            System.out.println("control");
        }
    }
}
