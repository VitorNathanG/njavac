import java.util.ArrayList;
import java.util.List;

/** An array converts to an array of a type with other type arguments, as an array of raw types. */
public class ArrayOfOtherArguments {
    static String over(List<String>[] values) {
        return "List<String>[]";
    }

    static String over(Object value) {
        return "Object";
    }

    static String compare(Comparable<String>[] values) {
        return "Comparable<String>[]";
    }

    static String compare(Object value) {
        return "Object";
    }

    static String all(List<String>... values) {
        return "List<String>...";
    }

    static String all(Object value, Object... values) {
        return "Object, Object...";
    }

    public static void main(String[] args) {
        ArrayList<Integer>[] integers = new ArrayList[1];
        System.out.println(over(integers));
        System.out.println(compare(new Integer[] {1}));
        // The method applies without the creation of an array for its variable arity.
        System.out.println(all(integers));
    }
}
