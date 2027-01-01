package shelves;

import java.util.ArrayList;
import java.util.List;

public class Shelf {
    public static List<String> words;
    public static List<? extends CharSequence> characters;
    public static Comparable<Integer> number;
    public static Class<String> type;
    @SuppressWarnings("unchecked")
    public static List<String>[] groups = new List[2];

    public static ArrayList<String> names() {
        ArrayList<String> names = new ArrayList<>();
        names.add("first");
        names.add("second");
        return names;
    }

    @SuppressWarnings("rawtypes")
    public static List raw() {
        return new ArrayList<String>();
    }
}
