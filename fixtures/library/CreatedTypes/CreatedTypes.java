import creations.Makers;
import java.io.FileNotFoundException;
import java.util.AbstractMap;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Comparator;
import java.util.HashMap;
import java.util.LinkedList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.concurrent.atomic.AtomicReference;

public class CreatedTypes extends Makers {
    static final Map<String, Integer> COUNTS = new HashMap<String, Integer>(4);
    final List<String> names = new ArrayList<String>();
    final Collection<?>[] mixed = {new ArrayList<Integer>(), new LinkedList<String>()};

    CreatedTypes() {
        this(new ArrayList<String>(3));
    }

    CreatedTypes(List<String> first) {
        first.add("first");
        names.addAll(first);
    }

    static void print(Object value) {
        System.out.println("object " + value);
    }

    static void print(String value) {
        System.out.println("string " + value);
    }

    static void print(int value) {
        System.out.println("int " + value);
    }

    static String kind(List<String> values) {
        return "strings";
    }

    static String kind(Collection<Integer> values) {
        return "integers";
    }

    static void collections(boolean flag) {
        List<String> names = new ArrayList<String>();
        names.add("name");
        print(new ArrayList<String>(names).get(0));
        print(new ArrayList<Object>(names).get(0));
        print(new ArrayList<CharSequence>(names).get(0).length());
        Map<String, List<Integer>> lists = new HashMap<String, List<Integer>>();
        lists.put("one", new ArrayList<Integer>());
        lists.get("one").add(1);
        print(lists.get("one").get(0) + 1);
        Map<String, Map<String, List<String>>> deep =
                new TreeMap<String, Map<String, List<String>>>();
        print(deep.size());
        print(new AbstractMap.SimpleEntry<String, Integer>("key", 5).getKey());
        int value = new AbstractMap.SimpleEntry<String, Integer>("key", 5).getValue();
        print(value);
        Comparator<Object> order = null;
        print(new TreeMap<String, Integer>(order).isEmpty());
        new ArrayList<List<?>>(2).add(names);
        print(kind(new ArrayList<String>()));
        print(kind(new ArrayList<Integer>()));
        print((flag ? new ArrayList<String>(names) : new ArrayList<String>()).get(0).length());
        print("" + new ArrayList<String>(names) + new java.util.ArrayList<int[]>());
        COUNTS.put("count", 3);
        COUNTS.put("count", COUNTS.get("count") + 1);
        print(COUNTS.get("count") + 1);
        print(new TreeMap<String, Integer>(COUNTS).get("count") + 2);
    }

    void members() {
        print(names.get(0));
        print(mixed[1].size());
        print(new Inner<String>("inner").get());
        print(new Inner<Integer>(7).get() + 1);
    }

    static void constructors() {
        List<String> strings = new ArrayList<String>();
        print(new Choice<String>(strings).chosen);
        print(new Choice<Integer>(strings).chosen);
        print(new Choice<Integer>((List) strings).chosen);
        print(new Row<String>("a", "b").cells.getClass().getName());
        print(new Row<List<String>>(strings).cells.getClass().getName());
        print(new Row<Integer>().cells.length);
    }

    static void exceptions() {
        List<FileNotFoundException> thrown = new ArrayList<FileNotFoundException>();
        try {
            print(new Checked<FileNotFoundException>(thrown).thrown.size());
            thrown.add(new FileNotFoundException("lost"));
            new Checked<FileNotFoundException>((List) thrown);
        } catch (FileNotFoundException e) {
            print(e.getMessage());
        }
        print(new Checked<RuntimeException>(new ArrayList<RuntimeException>()).thrown.size());
    }

    static void pollution() {
        List numbers = new ArrayList();
        numbers.add(1);
        List<String> copy = new ArrayList<String>(numbers);
        print(copy.size());
        try {
            print(new ArrayList<String>(numbers).get(0));
        } catch (ClassCastException e) {
            System.out.println("the element is no string");
        }
        try {
            new AtomicReference<String>(copy.get(0));
            System.out.println("not checked");
        } catch (ClassCastException e) {
            System.out.println("the argument is no string");
        }
    }

    public static void main(String[] args) {
        collections(args.length == 0);
        new CreatedTypes().members();
        constructors();
        exceptions();
        pollution();
    }
}
