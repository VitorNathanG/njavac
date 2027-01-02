import java.io.IOException;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import sources.Source;
import sources.Texts;

public class ParameterizedMembers {
    interface Shape {
        Map<String, ?> NONE = new HashMap();

        List<Integer> sizes(Map<String, ? extends Number> named);

        default Collection<String> names() {
            return null;
        }
    }

    abstract static class Base {
        static List<Integer> single(int value) {
            List<Integer> result = new ArrayList();
            result.add(value);
            return result;
        }

        List<String> make(List<Integer> numbers) throws IOException {
            List<String> result = new ArrayList();
            result.add("made of " + numbers.get(0));
            return result;
        }
    }

    static class Square extends Base implements Shape {
        // A raw signature overrides the one with type arguments.
        ArrayList make(List numbers) {
            ArrayList result = new ArrayList();
            result.add("raw");
            return result;
        }

        public ArrayList<Integer> sizes(Map<String, ? extends Number> named) {
            ArrayList<Integer> result = new ArrayList();
            result.add(named.get("side").intValue());
            return result;
        }

        public List<String> names() {
            try {
                return super.make(single(4));
            } catch (IOException e) {
                return null;
            }
        }
    }

    static class Words extends Texts {
        private String last = "first";

        public String next() {
            return last;
        }

        public void push(String value) {
            last = value;
        }

        public List<String> all(List<? extends String> more) {
            return new ArrayList(more);
        }

        public ArrayList<String> keep(List<String> values) {
            return new ArrayList(values);
        }

        public void print(List<?> values) {
            System.out.println("words " + values.get(0));
        }

        public String describe(List<String> values) {
            return "words " + values.get(0).length();
        }
    }

    final Map<String, List<Integer>> numbers;
    static List<Integer> polluted;
    List<?> any;

    ParameterizedMembers(Map<String, List<Integer>> numbers, final List<? super Integer> sink) {
        this.numbers = numbers;
        sink.add(1);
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

    static List<String> same(List<String> values) {
        return values;
    }

    static String kind(List<String> values) {
        return "strings";
    }

    static String kind(Collection<Integer> values) {
        return "integers";
    }

    static String kind(Object value) {
        return "object";
    }

    static List<String> strings() {
        List<String> result = new ArrayList();
        result.add("abc");
        return result;
    }

    static List<Integer> notIntegers() {
        List result = new ArrayList();
        result.add("text");
        return result;
    }

    static int first(Iterator<? extends List<? extends Number>> lists) {
        return lists.next().get(0).intValue();
    }

    static Runnable printer(List<String> values) {
        return new Runnable() {
            final List<String> own = values;

            public void run() {
                print(values.get(0));
                print(own.get(0).length());
            }
        };
    }

    static void calls() throws IOException {
        print(same(strings()).get(0));
        print(same((List) strings()).get(0));
        print(kind(strings()));
        print(kind(Base.single(1)));
        print(kind(new HashMap()));
        List<List<Integer>> lists = new ArrayList();
        lists.add(Base.single(6));
        print(first(lists.iterator()));
        printer(strings()).run();
        Base base = new Square();
        print(base.make(Base.single(2)).get(0));
        Map<String, Integer> named = new HashMap();
        named.put("side", 9);
        Shape shape = new Square();
        print(shape.sizes(named).get(0));
        print(new Square().names().get(0));
        print(Shape.NONE.size());
    }

    static void overridden() {
        Words words = new Words();
        Source<String> source = words;
        source.push("pushed");
        print(source.next());
        print(source.all(strings()).get(0));
        print(source.describe(strings()));
        print(words.keep(strings()).get(0));
        print(((Texts) words).keep(strings()).get(0));
        words.print(strings());
        Source raw = words;
        try {
            raw.push(1);
        } catch (ClassCastException e) {
            System.out.println("the bridge casts");
        }
    }

    static void fields() {
        Map<String, List<Integer>> numbers = new HashMap();
        numbers.put("eight", Base.single(8));
        List<Object> sink = new ArrayList();
        ParameterizedMembers members = new ParameterizedMembers(numbers, sink);
        print(members.numbers.get("eight").get(0) + 1);
        print(sink.get(0));
        members.any = strings();
        print(members.any.get(0));
        polluted = notIntegers();
        print(polluted.get(0) == null);
        try {
            print(polluted.get(0) + 1);
        } catch (ClassCastException e) {
            System.out.println("the field is polluted");
        }
        try {
            print(notIntegers().get(0) + 1);
        } catch (ClassCastException e) {
            System.out.println("the result is polluted");
        }
    }

    public static void main(String[] args) throws IOException {
        calls();
        overridden();
        fields();
    }
}
