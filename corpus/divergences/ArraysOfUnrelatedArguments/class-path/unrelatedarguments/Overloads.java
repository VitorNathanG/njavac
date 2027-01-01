package unrelatedarguments;

import java.util.ArrayList;
import java.util.List;

public class Overloads {
    @SuppressWarnings("unchecked")
    public static ArrayList<Integer>[] ofIntegers() {
        return new ArrayList[1];
    }

    public static String pick(ArrayList<Integer>[] values) {
        return "ArrayList<Integer>[]";
    }

    public static String pick(List<String>[] values) {
        return "List<String>[]";
    }
}
