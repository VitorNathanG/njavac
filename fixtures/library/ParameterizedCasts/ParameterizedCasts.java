import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

public class ParameterizedCasts {
    static String kind(Collection<Integer> values) {
        return "integers";
    }

    static String kind(List<String> values) {
        return "strings";
    }

    static void hierarchy(Object value, List raw, boolean flag) {
        System.out.println(((List<String>) value).get(0).length());
        List<String> strings = (List<String>) value;
        ArrayList<String> same = (ArrayList<String>) strings;
        System.out.println(same.get(0) + kind((List<String>) raw));
        System.out.println(kind((Collection<Integer>) raw));
        System.out.println(((List<String>) (flag ? value : raw)).get(0));
        Map<String, List<Integer>> map = (Map<String, List<Integer>>) (Object) new HashMap();
        map.put("one", new ArrayList<Integer>());
        map.get("one").add(1);
        System.out.println(((Map<String, List<Integer>>) map).get("one").get(0) + 1);
    }

    static void wildcards(Object value) {
        List<Integer> integers = new ArrayList<Integer>();
        integers.add(7);
        List<? extends Number> numbers = (List<? extends Number>) integers;
        System.out.println(numbers.get(0).intValue());
        System.out.println(((List<Integer>) numbers).get(0) + 1);
        System.out.println(((List<?>) value).get(0));
        Comparable<Integer> five = (Comparable<Integer>) 5;
        System.out.println(five.compareTo(6));
        System.out.println(((Comparable<String>) "a").compareTo("b"));
    }

    static void arrays(Object value) {
        List<String>[] rows = (List<String>[]) new List[1];
        rows[0] = (List<String>) value;
        System.out.println(rows[0].get(0).length());
        Object array = rows;
        // The type argument is not tested.
        List<Integer>[] others = (List<Integer>[]) array;
        System.out.println(others[0].size());
        try {
            System.out.println(((ArrayList<String>[]) array).length);
        } catch (ClassCastException e) {
            System.out.println("no array of this class");
        }
    }

    static void failures(Object value) {
        try {
            System.out.println((Map<String, String>) value);
        } catch (ClassCastException e) {
            System.out.println("no map");
        }
        List<Integer> integers = (List<Integer>) value;
        System.out.println(integers.size());
        try {
            int first = integers.get(0);
            System.out.println(first);
        } catch (ClassCastException e) {
            System.out.println("no integer");
        }
        System.out.println((List<String>) null);
    }

    public static void main(String[] args) {
        List<String> strings = new ArrayList<String>();
        strings.add("text");
        hierarchy(strings, strings, args.length == 0);
        wildcards(strings);
        arrays(strings);
        failures(strings);
    }
}
