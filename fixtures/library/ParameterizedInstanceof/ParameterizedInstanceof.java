import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedList;
import java.util.List;
import java.util.Map;
import java.util.Set;

public class ParameterizedInstanceof {
    static void widening(ArrayList<String> strings, ArrayList<String> none) {
        System.out.println(strings instanceof List<String>);
        System.out.println(none instanceof List<String>);
        System.out.println(strings instanceof List<? extends CharSequence>);
        System.out.println(null instanceof Map<String, List<Integer>>);
    }

    static void unbounded(Object value, List raw) {
        System.out.println(value instanceof List<?>);
        System.out.println(value instanceof Map<?, ?>);
        System.out.println(raw instanceof ArrayList<?>);
        if (value instanceof List<?> && ((List<?>) value).size() > 0) {
            System.out.println(((List<?>) value).get(0));
        }
        String kind = value instanceof Map<?, ?> ? "map" : value instanceof List<?> ? "list" : "";
        System.out.println(kind);
    }

    static void narrowing(List<Integer> integers, List<? extends Number> numbers) {
        System.out.println(integers instanceof ArrayList<Integer>);
        System.out.println(integers instanceof LinkedList<Integer>);
        System.out.println(numbers instanceof ArrayList<? extends Number>);
        System.out.println(integers instanceof LinkedList<? extends Number>);
        // The two interfaces only have supertypes in common.
        System.out.println(integers instanceof Set<Integer>);
        System.out.println(numbers instanceof Set<? extends Number>);
    }

    static void nested(List<List<Integer>> rows, Map<String, List<List<Integer>>> tables) {
        System.out.println(rows instanceof ArrayList<List<Integer>>);
        System.out.println(tables instanceof HashMap<String, List<List<Integer>>>);
        boolean isSmall = rows.size() < 2, isList = rows instanceof LinkedList<List<Integer>>;
        System.out.println(isSmall + " " + isList);
    }

    static void arrays(List<Integer>[] row, List<Integer>[][] table, Object value) {
        System.out.println(row instanceof ArrayList<Integer>[]);
        System.out.println(table instanceof ArrayList<Integer>[][]);
        System.out.println(table instanceof LinkedList<Integer>[][]);
        System.out.println(value instanceof List<?>[][]);
        System.out.println(value instanceof Set<?>[]);
    }

    public static void main(String[] args) {
        ArrayList<String> strings = new ArrayList<String>();
        strings.add("text");
        widening(strings, null);
        unbounded(strings, strings);
        unbounded(new HashMap<String, String>(), null);
        ArrayList<Integer> integers = new ArrayList<Integer>();
        narrowing(integers, integers);
        List<List<Integer>> rows = new ArrayList<List<Integer>>();
        nested(rows, new HashMap<String, List<List<Integer>>>());
        List<Integer>[][] table = (List<Integer>[][]) new ArrayList[1][1];
        arrays(table[0], table, table);
        arrays((List<Integer>[]) new List[1], null, new HashSet[1]);
    }
}
