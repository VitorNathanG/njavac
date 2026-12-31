import cast.Source;

public class CastThroughLowerBound {
    public static void main(String[] args) {
        // `Num` is a subtype of `Number` here, so the cast widens and checks nothing.
        Object number = (Number) Source.ANY.num(); // javac: error
        System.out.println(number != null);
        // An object passes if such a cast of it succeeds.
        System.out.println(Source.ANY.num() instanceof Number);
        System.out.println((Number) Source.ANY.num() instanceof Number);
        System.out.println((args.length == 0 ? (Number) Source.ANY.num() : (Number) 1) instanceof Number);
        Object twice = (java.io.Serializable) (Number) Source.ANY.num();
        // The type `Object` is no subtype of `Number`, so this tests the class.
        System.out.println(number instanceof Number);
        try {
            Number[] array = {(Number) Source.ANY.num()};
        } catch (ArrayStoreException e) {
            System.out.println("array");
        }
        // The variable has the class `Number` in the virtual machine.
        try {
            Number variable = (Number) Source.ANY.num();
        } catch (ClassCastException e) {
            System.out.println("variable");
        }
        Number one = 1;
        System.out.println(Source.ANY.num() == one);
        System.out.println(one != Source.ANY.num());
        try {
            Source.TEXT.num().number += "x";
        } catch (ClassCastException e) {
            System.out.println("concatenation");
        }
    }
}
