import java.util.ArrayList;
import java.util.List;

/** Both methods apply, and neither parameter type is a subtype of the other one. */
public class ArraysOfUnrelatedArguments {
    static String pick(ArrayList<Integer>[] values) {
        return "ArrayList<Integer>[]";
    }

    static String pick(List<String>[] values) {
        return "List<String>[]";
    }

    public static void main(String[] args) {
        ArrayList<Integer>[] values = new ArrayList[1];
        System.out.println(pick(values)); // error: NJS0001
    }
}
