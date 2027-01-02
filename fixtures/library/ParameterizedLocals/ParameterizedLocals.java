import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import steps.Step;

public class ParameterizedLocals {
    static class Point {
        final int x;

        Point(int x) {
            this.x = x;
        }

        int twice() {
            return 2 * x;
        }
    }

    static void print(Object value) {
        System.out.println("object " + value);
    }

    static void print(String value) {
        System.out.println("string " + value);
    }

    static void declared() {
        List<Point> points = new ArrayList();
        points.add(new Point(4));
        points.add(new Point(5));
        System.out.println(points.get(0).twice() + points.get(1).x);
        final List<? extends Point> read = points, same;
        same = read;
        System.out.println(same.get(1).twice());
        List<? super String> written = new ArrayList();
        written.add("a");
        print(written.get(0));
        Map<String, List<Integer>> numbers = new HashMap();
        List<Integer> few = new ArrayList();
        few.add(7);
        numbers.put("few", few);
        int seven = numbers.get("few").get(0);
        System.out.println(seven + numbers.get("few").get(0).intValue());
        Map.Entry<String, List<Integer>> entry = numbers.entrySet().iterator().next();
        print(entry.getKey());
        System.out.println(entry.getValue().get(0) + 1);
    }

    static void loops() {
        List<String> first = new ArrayList();
        first.add("one");
        first.add("two");
        List[] lists = {first, first};
        for (List<String> list : lists) {
            print(list.get(1));
            System.out.println(list.get(0).length());
        }
        for (Iterator<String> each = first.iterator(); each.hasNext(); ) {
            print(each.next());
        }
    }

    static void unchecked() {
        List raw = new ArrayList();
        raw.add("text");
        List<Integer> numbers = raw;
        print(numbers.get(0) == null);
        try {
            int number = numbers.get(0);
            System.out.println(number);
        } catch (ClassCastException e) {
            System.out.println("no Integer");
        }
    }

    // The type argument tells that `close` throws no checked exception.
    static void resources() {
        try (Step<RuntimeException> quiet = new Step("quiet", null);
                Step<IllegalStateException> loud = new Step("loud", new IllegalStateException("a"))) {
            System.out.println(loud.failure().getMessage());
        } catch (IllegalStateException e) {
            System.out.println("caught " + e.getMessage());
        }
    }

    static Runnable captured(int count) {
        List<String> names = new ArrayList();
        names.add("captured");
        class Printer implements Runnable {
            public void run() {
                print(names.get(0));
                System.out.println(names.get(0).length() + count);
            }
        }
        return new Printer();
    }

    public static void main(String[] args) {
        declared();
        loops();
        unchecked();
        resources();
        captured(3).run();
    }
}
