import static java.util.Map.Entry;

import java.util.AbstractList;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Callable;
import java.util.function.Function;
import java.util.function.Supplier;

/** Classes and interfaces whose supertypes are generic classes without type arguments. */
public class RawSupertypes {
    static class Item implements Comparable {
        final int weight;

        Item(int weight) {
            this.weight = weight;
        }

        @Override
        public int compareTo(Object other) {
            return Integer.compare(weight, ((Item) other).weight);
        }

        @Override
        public String toString() {
            return "item " + weight;
        }
    }

    static class Names extends ArrayList {
        Names(Object first) {
            super(1);
            add(first);
        }

        @Override
        public boolean add(Object name) {
            return super.add("<" + name + ">");
        }

        // The method has type parameters, which the raw type does not have.
        @Override
        public Object[] toArray(Object[] target) {
            System.out.println("to array");
            return super.toArray(target);
        }
    }

    static class LongNames extends Names {
        LongNames() {
            super("first");
        }

        @Override
        public String get(int index) {
            return super.get(index) + "!";
        }
    }

    /** The JDK has the bridge from `put(Object, Object)`. */
    static class States extends EnumMap {
        States() {
            super(Thread.State.class);
        }

        @Override
        public Object put(Enum state, Object value) {
            System.out.println("put " + state);
            return super.put(state, value);
        }
    }

    static class Greeting {
        public String get() {
            return "hello";
        }

        public String call() {
            return "called";
        }
    }

    /** The superclass has the methods, and this class gets their bridges. */
    static class Greeter extends Greeting implements Supplier, Callable {
    }

    interface Step extends Function {
        default Function twice() {
            return andThen(this);
        }
    }

    static class Append implements Step {
        @Override
        public String apply(Object value) {
            return value + "+";
        }

        @Override
        public Function compose(Function before) {
            System.out.println("compose");
            return Step.super.compose(before);
        }
    }

    static class Pair implements Entry {
        private Object value = "value";

        @Override
        public Object getKey() {
            return "key";
        }

        @Override
        public Object getValue() {
            return value;
        }

        @Override
        public Object setValue(Object next) {
            Object old = value;
            value = next;
            return old;
        }
    }

    static String kind(Object value) {
        return "object";
    }

    static String kind(String value) {
        return "string";
    }

    static String kind(List<String> value) {
        return "list";
    }

    static void sorted() {
        List items = new ArrayList();
        for (int weight = 3; weight > 0; weight--) {
            items.add(new Item(weight * 7 % 5));
        }
        items.sort(null);
        System.out.println(items);
        Comparator backwards = new Comparator() {
            @Override
            public int compare(Object left, Object right) {
                return ((Comparable) right).compareTo(left);
            }
        };
        items.sort(backwards);
        System.out.println(items + " " + backwards.reversed().compare(items.get(0), items.get(1)));
    }

    static void names() {
        Names names = new Names("a");
        names.addAll(new Names("b"));
        int length = names.toArray(new Object[0]).length;
        System.out.println(names + kind(names.get(0)) + kind(names) + length);
        LongNames more = new LongNames();
        List list = more;
        System.out.println(list.get(0) + kind(more.get(0)) + more.get(0).length());
        List<String> texts = more;
        System.out.println(texts.get(0).length() + " " + (more instanceof List) + (texts == list));
    }

    static void maps() {
        States states = new States();
        Map map = states;
        map.putIfAbsent(Thread.State.NEW, 1);
        states.put(Thread.State.BLOCKED, "two");
        System.out.println(states + " " + states.get(Thread.State.NEW));
        class Counted extends HashMap {
            int reads;

            @Override
            public Object get(Object key) {
                reads++;
                return super.get(key);
            }
        }
        Counted counted = new Counted();
        counted.put("k", new Pair().setValue(3));
        System.out.println(counted.get("k") + " " + counted.get("none") + " " + counted.reads);
        Entry entry = new Pair();
        System.out.println(entry.setValue(4) + " " + entry.getKey() + entry.getValue());
    }

    static void functions() throws Exception {
        Greeter greeter = new Greeter();
        Supplier supplier = greeter;
        Callable callable = greeter;
        System.out.println(supplier.get() + " " + callable.call() + " " + greeter.get().length());
        Append append = new Append();
        System.out.println(append.twice().apply("x") + " " + append.compose(append).apply("y"));
    }

    static void lists() {
        List squares = new AbstractList() {
            @Override
            public Object get(int index) {
                return index * index;
            }

            @Override
            public int size() {
                return 4;
            }
        };
        int sum = 0;
        for (Iterator it = squares.iterator(); it.hasNext(); ) {
            sum += (Integer) it.next();
        }
        System.out.println(sum + " " + squares.indexOf(9) + squares.subList(1, 3));
    }

    /** The raw type converts to any type with type arguments. */
    static void polluted() {
        Comparable<String> comparable = new Item(1);
        try {
            System.out.println(comparable.compareTo("text"));
        } catch (ClassCastException expected) {
            System.out.println("not an item");
        }
        List<Integer> numbers = new Names(5);
        try {
            int number = numbers.get(0);
            System.out.println(number);
        } catch (ClassCastException expected) {
            System.out.println("not a number");
        }
    }

    public static void main(String[] args) throws Exception {
        sorted();
        names();
        maps();
        functions();
        lists();
        polluted();
    }
}
