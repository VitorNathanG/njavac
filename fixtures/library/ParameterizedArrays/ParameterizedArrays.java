import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

public class ParameterizedArrays {
    interface Table {
        List<?>[] EMPTY = {null, null};

        Collection<String>[] columns(List<String>... cells);
    }

    abstract static class Sheet {
        final List<String>[] rows;

        Sheet(List<String>... rows) {
            this.rows = rows;
        }

        String describe(int first, List<String>... more) {
            return "sheet " + first + " " + more.length;
        }
    }

    static class Page extends Sheet implements Table {
        Page(List<String> row) {
            super(row, row);
        }

        Page() {
            super();
        }

        public List<String>[] columns(List<String>[] cells) {
            return cells;
        }

        String describe(int first, List<String>... more) {
            return "page " + super.describe(first + 1, more[0]);
        }
    }

    Map<String, List<Integer>> named[], single;
    static List<Integer>[] shared;

    static void print(Object value) {
        System.out.println("object " + value);
    }

    static void print(String value) {
        System.out.println("string " + value);
    }

    static void print(int value) {
        System.out.println("int " + value);
    }

    static List<String> strings(String value) {
        List<String> result = new ArrayList();
        result.add(value);
        return result;
    }

    static List<String>[] pair(String first, String second)[] {
        List<String>[][] result = new List[1][2];
        result[0][0] = strings(first);
        result[0][1] = strings(second);
        return result;
    }

    static int count(List<String>... lists) {
        return lists == null ? -1 : lists.length;
    }

    static String classOf(Collection<? extends Number>... values) {
        return values.getClass().getName();
    }

    static String select(List<String>... values) {
        return "many " + values.length;
    }

    static String select(List<String> value) {
        return "one";
    }

    static String select(Object value) {
        return "object";
    }

    static void calls() {
        List<String> value = strings("value");
        print(count());
        print(count(value));
        print(count(value, null, value));
        print(count(pair("a", "b")[0]));
        print(count(null));
        print(classOf());
        print(classOf(new ArrayList[1]));
        print(select(value));
        print(select(value, value));
        print(select(pair("a", "b")[0]));
        print(select(new int[1]));
        Sheet sheet = new Page(value);
        print(sheet.rows.length);
        print(sheet.rows[1].get(0));
        print(new Page().rows.length);
        print(sheet.describe(1, value, value));
        print(((Table) sheet).columns(value, null)[0].iterator().next());
        Sheet own = new Sheet(value, value, value) {
            final List<String>[] copy = rows.clone();

            String describe(int first, List<String>... more) {
                return "own " + copy.length + copy[2].get(0);
            }
        };
        print(own.describe(0));
    }

    static void uses() {
        List<String>[][] pairs = pair("first", "second");
        print(pairs[0][1].get(0));
        for (List<String>[] lists : pairs) {
            for (List<String> list : lists) {
                print(list.get(0).length());
            }
        }
        Collection<String>[] wider = pairs[0];
        print(wider[0].iterator().next());
        try {
            wider[0] = new java.util.HashSet();
        } catch (ArrayStoreException e) {
            System.out.println("the array has lists");
        }
        Runnable run = new Runnable() {
            public void run() {
                print(wider[1].iterator().next());
            }
        };
        run.run();
        ParameterizedArrays arrays = new ParameterizedArrays();
        arrays.single = new TreeMap();
        arrays.named = new Map[] {arrays.single, new HashMap()};
        List<Integer> numbers = new ArrayList();
        numbers.add(7);
        arrays.named[0].put("seven", numbers);
        print(arrays.single.get("seven").get(0) + 1);
    }

    static void creations() {
        List<?>[] lists = new List<?>[2];
        lists[1] = strings("created");
        print(lists[1].get(0));
        print(lists.getClass().getName());
        List<?>[][] nested = {{strings("nested")}, {}, new ArrayList<?>[] {null}};
        print(nested[0][0].get(0));
        print(nested[2].getClass().getName());
        print(nested.length);
        Object partly = new Map.Entry<?, ? extends Object>[2][3][];
        print(partly.getClass().getName());
        print(Table.EMPTY.length);
        for (Class<?>[] classes = {int.class, String.class}; classes != null; classes = null) {
            print(classes[1].getName());
        }
    }

    static void pollution() {
        List raw = new ArrayList();
        raw.add("text");
        shared = new List[] {raw};
        print(shared[0].get(0) == null);
        try {
            print(shared[0].get(0) + 1);
        } catch (ClassCastException e) {
            System.out.println("the element is polluted");
        }
    }

    static void reflection() throws Exception {
        print(ParameterizedArrays.class.getDeclaredField("named").getGenericType());
        print(ParameterizedArrays.class.getDeclaredField("shared").getGenericType());
        Constructor<?> constructor = Sheet.class.getDeclaredConstructor(List[].class);
        print(constructor.toGenericString());
        Method[] methods = Page.class.getDeclaredMethods();
        String[] names = new String[methods.length];
        for (int i = 0; i < names.length; i++) {
            names[i] = methods[i].toGenericString() + " " + methods[i].isVarArgs();
        }
        Arrays.sort(names);
        for (String name : names) {
            print(name);
        }
    }

    public static void main(String[] args) throws Exception {
        calls();
        uses();
        creations();
        pollution();
        reflection();
    }
}
