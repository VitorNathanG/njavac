import selected.Outer;
import selected.Source;

public class SelectedThroughLowerBound {
    public static void main(String[] args) {
        // A `List<String>` is a subtype of `List<Integer>` through the wildcard, and the virtual
        // machine sees no difference.
        Source.strings().lists().over(Source.words());
        // `Number` is no supertype of the class `String`, so the value is cast.
        try {
            Source.text().numbers().over("a");
        } catch (ClassCastException e) {
            System.out.println("argument");
        }
        Source.text().numbers().over((String) null);
        // Two wildcards lead to the parameter.
        try {
            Source.text().tasks().over("a");
        } catch (ClassCastException e) {
            System.out.println("two wildcards");
        }
        // The value is boxed, and the parameter has the type of an interface.
        try {
            Source.text().tasks().over(1);
        } catch (ClassCastException e) {
            System.out.println("boxed");
        }
        // Only one operand needs the cast.
        try {
            Source.text().numbers().over(args.length == 0 ? "a" : 1);
        } catch (ClassCastException e) {
            System.out.println("operand");
        }
        // A `String[]` is a subtype of `Number[]` in the call, as `String` is one of `Number`.
        try {
            Source.text().numbers().all(new String[1]);
        } catch (ClassCastException e) {
            System.out.println("array");
        }
        Source.comparable().numbers().all(Source.fives());
        // The type argument needs the wildcard. The virtual machine sees no difference.
        Source.text().numbers().each(Source.words());
        // The value is unboxed after the wildcards.
        try {
            Source.text().tasks().count("a");
        } catch (ClassCastException e) {
            System.out.println("unboxed text");
        }
        try {
            Source.text().tasks().count((String) null);
        } catch (NullPointerException e) {
            System.out.println("unboxed null");
        }
        Source.comparable().tasks().count(Source.five());
        // The value is the argument of a constructor.
        try {
            Source.text().numbers().new Item("a");
        } catch (ClassCastException e) {
            System.out.println("constructor");
        }
        try {
            Source.text().outer().new Inner("a") { };
        } catch (ClassCastException e) {
            System.out.println("anonymous class");
        }
        try {
            new Sub();
        } catch (ClassCastException e) {
            System.out.println("constructor of the superclass");
        }
    }

    static class Sub extends Outer.Inner {
        Sub() {
            Source.text().outer().super("a");
        }
    }
}
