import declared.Holder;
import declared.Source;

public class CastToDeclaredParameter {
    public static void main(String[] args) throws Throwable {
        StringBuilder text = new StringBuilder("ab");
        // `StringBuilder` is a subtype of `String` through the wildcard. The parameter has the type
        // `Object` in the declaration, and then the type `CharSequence`.
        Holder.ofStrings().put(Source.builder().texts(), text); // javac: error
        Holder.ofStrings().read(Source.builder().texts(), args.length == 0 ? text : null);
        // The declared type of the parameter is no supertype of the class of the value.
        try {
            Source.builder().tasks().all(1);
        } catch (ArrayStoreException e) {
            System.out.println("element");
        }
        // The result of a concatenation is cast to the declared type of a field. The virtual machine
        // checks it when an array element is stored.
        try {
            Source.strings().tasks().item += "a";
        } catch (ClassCastException e) {
            System.out.println("concatenation");
        }
        try {
            Source.strings().tasks().items[0] += "a";
        } catch (ArrayStoreException e) {
            System.out.println("concatenation in an array");
        }
        // The operand is an `Object[]` through the wildcard, so the parameter is one, too.
        count(false);
        try {
            count(true);
        } catch (ClassCastException e) {
            System.out.println("operand");
        }
    }

    static void count(boolean isGiven) throws Throwable {
        Source.count().invokeExact(isGiven ? Source.objects().below() : null);
    }
}
