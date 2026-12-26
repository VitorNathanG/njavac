import outside.Above;

public class CastOutsideBound {
    static void print(Number number) {
        System.out.println(number);
    }

    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        try {
            Above.text().numeric().set("a");
        } catch (ClassCastException e) {
            System.out.println("argument");
        }
        try {
            Above.text().numeric().second(1, "a");
        } catch (ClassCastException e) {
            System.out.println("second argument");
        }
        try {
            Above.text().numeric().set(isEmpty ? "a" : null);
        } catch (ClassCastException e) {
            System.out.println("operand");
        }
        Above.text().numeric().set(isEmpty ? null : "a");
        try {
            Above.text().numeric().array(new String[0]);
        } catch (ClassCastException e) {
            System.out.println("array argument");
        }
        try {
            Object stored = Above.text().numeric().value = "a";
            System.out.println(stored);
        } catch (ClassCastException e) {
            System.out.println("field");
        }
        try {
            Above.text().numeric().values = new String[0];
        } catch (ClassCastException e) {
            System.out.println("array field");
        }
        // The value of an element is checked when it is stored.
        try {
            print(Above.text().numeric().elements()[0] = "a");
        } catch (ArrayStoreException e) {
            System.out.println("element");
        }
        print(Above.text().numeric().elements()[0] = (String) null);
    }
}
