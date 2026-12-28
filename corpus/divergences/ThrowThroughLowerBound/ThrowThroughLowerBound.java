import failing.Failures;

public class ThrowThroughLowerBound {
    public static void main(String[] args) throws Throwable {
        // `Object` is a subtype of the type variable, and that of `Throwable`.
        try {
            throw Failures.objects().failure(); // javac: error
        } catch (Exception e) {
            System.out.println("failure " + e.getMessage());
        }
        // The class of the object is checked before the value is thrown.
        try {
            throw Failures.objects().other();
        } catch (ClassCastException e) {
            System.out.println("other");
        }
        try {
            throw Failures.objects().none();
        } catch (NullPointerException e) {
            System.out.println("null");
        }
        // The operand is no `Runnable`, the bound of its own type variable.
        boolean isValue = args.length == 0;
        try {
            throw isValue ? Failures.objects().mixed().value() : null;
        } catch (java.io.IOException e) {
            System.out.println("operand " + e.getMessage());
        }
        // The value is no `Exception`, the bound of its type variable, but it is a `Throwable`.
        try {
            throw isValue ? Failures.objects().strict().value() : null;
        } catch (Error e) {
            System.out.println("bound " + e.getMessage());
        }
    }
}
