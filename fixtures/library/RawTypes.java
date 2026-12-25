import java.util.ArrayList;
import java.util.Collection;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

public class RawTypes {
    static Map environment = System.getenv();
    static Class type = String.class;

    static String kind(Object value) {
        return "object";
    }

    static String kind(String value) {
        return "string";
    }

    static String kind(Collection value) {
        return "collection";
    }

    static String kind(List value) {
        return "list";
    }

    static void lists() {
        List list = new ArrayList();
        System.out.println(list.add("b") + " " + list.add("a") + " " + list.add(3));
        list.add(1, 'c');
        System.out.println(list + " " + list.get(0) + kind(list.get(0)) + kind(list));
        // The index and the element.
        System.out.println(list.remove(1) + " " + list.remove((Object) 3) + " " + list);
        String first = (String) list.get(0);
        System.out.println(first.length() + kind(first) + kind(list.subList(0, 1)));
        List copy = new ArrayList(list);
        System.out.println(copy.addAll(list) + " " + copy + copy.equals(list) + (copy == list));
        Object[] all = copy.toArray();
        String[] texts = (String[]) copy.toArray(new String[0]);
        System.out.println(all.length + texts[3] + copy.toArray(new Object[5])[4]);
        Comparator byText = java.text.Collator.getInstance();
        byText = byText.reversed();
        System.out.println(byText.compare("a", "b"));
        copy.sort(byText);
        System.out.println(copy + " " + copy.indexOf("a") + copy.contains(null));
        copy.sort(null);
        System.out.println(copy);
        for (Iterator it = copy.iterator(); it.hasNext(); ) {
            Object value = it.next();
            if (value.equals("a")) {
                it.remove();
            }
        }
        System.out.println(copy);
    }

    static void maps() {
        Map map = new TreeMap();
        System.out.println(map.put("one", 1) + " " + map.put("two", 2L) + " " + map.put("one", 1.5));
        for (Iterator it = map.entrySet().iterator(); it.hasNext(); ) {
            Map.Entry entry = (Map.Entry) it.next();
            System.out.println(entry.getKey() + "=" + entry.getValue() + kind(entry.getKey()));
            entry.setValue(entry.getValue() + "!");
        }
        int size = new HashMap(map).size();
        System.out.println(map.get("two") + " " + map.getOrDefault("six", '6') + size);
        System.out.println(map.keySet().iterator().next() + " " + map.values());
        System.out.println(((TreeMap) map).firstEntry().getKey());
    }

    static void conversions(boolean first) {
        List list = new ArrayList();
        ArrayList other = new ArrayList();
        Collection third = first ? list : other;
        System.out.println((third == list) + " " + (list != other) + " " + (other == third));
        (first ? list : other).add("chosen");
        (list == null ? null : list).add("list");
        System.out.println(list + " " + other);
        List[] lists = {list, other};
        ArrayList[] narrow = {other};
        lists[1].add(lists.clone()[0].size());
        System.out.println(lists[1] + " " + (lists == narrow) + (first ? lists : narrow).length);
        Comparable number = 5;
        System.out.println(number.compareTo(7) + " " + (number == Integer.valueOf(5)));
        System.out.println(environment.get("") + " " + (environment.size() > 0));
        System.out.println(type.cast("text") + " " + type.isInstance(1) + type.getSimpleName());
        System.out.println(String.class.getInterfaces()[0].cast("interface"));
    }

    public static void main(String[] args) {
        lists();
        maps();
        conversions(true);
        conversions(false);
    }
}
