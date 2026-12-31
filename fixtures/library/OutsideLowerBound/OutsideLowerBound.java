import outside.Bounded;
import outside.Layered;

public class OutsideLowerBound {
    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;

        Bounded.text().quantity().set(null);
        Bounded.text().quantity().value = null;
        Bounded.text().quantity().all();
        Bounded.text().quantity().all((String) null);

        // No lower bound leads to a parameter other than the required one.
        Bounded.unknown().quantity().add(1);
        Bounded.text().ordered().order("a");

        // The declaration of the member has a wider type than the bound of the class.
        Bounded.big().amount().set(1L);
        System.out.println(Bounded.big().amount().value = 2L);
        // The first of several bounds is `Object`.
        Bounded.text().marked().set("a");
        System.out.println(Bounded.text().marked().value = "b");
        try {
            Runnable value = Bounded.text().marked().value = "c";
            System.out.println("stored " + value);
        } catch (ClassCastException e) {
            System.out.println("other bound");
        }
        // `Object` declares these methods, so the object need not be a `Runnable`.
        System.out.println(Bounded.text().filled().value.toString());
        System.out.println(Bounded.text().filled().value.equals("filled"));
        System.out.println(Bounded.text().filled().value.hashCode() == "filled".hashCode());
        System.out.println((isEmpty ? Bounded.text().filled().value : null).toString());
        System.out.println(Bounded.text().filled().values[0].toString());
        // The erasure of the array type is `Object[]`.
        System.out.println(Bounded.text().filled().rows.clone()[0].clone()[0].toString());
        try {
            Bounded.text().filled().value.run();
        } catch (ClassCastException e) {
            System.out.println("method of the other bound");
        }
        // The first bound has the method, and a later one extends it.
        System.out.println(Layered.steps().value.step());
        System.out.println(Layered.steps().values.clone().length);
        System.out.println(Layered.steps().values[0].step());
        try {
            System.out.println(Layered.steps().value.leap());
        } catch (ClassCastException e) {
            System.out.println("method of the later bound");
        }
        // Beside `null`, the operand is used like the `?:`.
        System.out.println((isEmpty ? Layered.steps().value : null).step());
        System.out.println((!isEmpty ? null : !isEmpty ? null : Layered.steps().values) == null);
        System.out.println((isEmpty ? Layered.steps().values : null).length);
        System.out.println((isEmpty ? (isEmpty ? Layered.steps().values : null) : null)[0].step());
        try {
            System.out.println((isEmpty ? Layered.steps().value : null).leap());
        } catch (ClassCastException e) {
            System.out.println("operand without the later bound");
        }

        try {
            Bounded.text().quantity().all("a");
        } catch (ArrayStoreException e) {
            System.out.println("variable arity");
        }
        try {
            Bounded.text().quantity().array()[0] = isEmpty ? "a" : null;
        } catch (ArrayStoreException e) {
            System.out.println("operand");
        }
        try {
            Bounded.text().quantity().array()[0] = "a";
        } catch (ArrayStoreException e) {
            System.out.println("element");
        }
    }
}
