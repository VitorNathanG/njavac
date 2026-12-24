import java.lang.reflect.Method;

public class VariableArity {
    static StringBuilder log = new StringBuilder();

    static String show(Object o) {
        if (o == null) {
            return "null";
        }
        if (o instanceof int[]) {
            String text = "ints";
            for (int i = 0; i < ((int[]) o).length; i++) {
                text += " " + ((int[]) o)[i];
            }
            return text;
        }
        if (o instanceof Object[]) {
            Object[] all = (Object[]) o;
            String name = o.toString();
            String text = name.substring(0, name.indexOf("@")) + "(";
            for (int i = 0; i < all.length; i++) {
                text += show(all[i]) + ",";
            }
            return text + ")";
        }
        return "" + o;
    }

    static String objects(Object... all) {
        return show(all);
    }

    static String ints(int... all) {
        return show(all);
    }

    static String after(String first, long second, final Object... rest) {
        return first + second + show(rest);
    }

    static String matrix(int[]... rows) {
        return show(rows);
    }

    static double sum(double... values) {
        double sum = 0;
        for (int i = 0; i < values.length; i++) {
            sum += values[i];
        }
        return sum;
    }

    static int logged(int i) {
        log.append(i).append(' ');
        return i;
    }

    static Integer none() {
        log.append("none ");
        return null;
    }

    static void fill(int... values) {
        values[0] = 7;
    }

    interface Joiner {
        String join(String... parts);

        default String none() {
            return "[" + join() + "]";
        }

        static int count(Object... all) {
            return all.length;
        }
    }

    static class Base implements Joiner {
        public String join(String... parts) {
            return "Base" + parts.length;
        }

        String fixedBelow(int... all) {
            return "Base" + all.length;
        }

        String variableBelow(int[] all) {
            return "Base" + all.length;
        }

        protected synchronized String all(Object... all) {
            return "Base " + show(all);
        }
    }

    static class Derived extends Base {
        String fixedBelow(int[] all) {
            return "Derived" + all.length;
        }

        String variableBelow(int... all) {
            return "Derived" + all.length;
        }

        protected String all(Object... all) {
            return super.all(all) + super.all(all, 1) + super.all();
        }
    }

    public static void main(String... args) {
        System.out.println(objects());
        System.out.println(objects(1, "a", null, 'c'));
        System.out.println(objects((Object) null));
        System.out.println(objects(null));
        System.out.println(objects((Object[]) null));
        System.out.println(objects(new String[] {"s"}));
        System.out.println(objects(new Object[0], 1));
        System.out.println(objects(new int[] {1}));
        System.out.println(objects(objects(), objects(objects(2))));
        System.out.println(ints());
        Integer five = 5;
        System.out.println(ints(1, five, (byte) 3, 'c'));
        System.out.println(ints(new int[] {4}));
        System.out.println(ints(null));
        System.out.println(after("a", 1));
        System.out.println(after("a", five, 2, "b"));
        System.out.println(after("a", 1, null, null));
        System.out.println(matrix(null, new int[] {1, 2}));
        System.out.println(sum(1, 2L, 3f, five, 'a'));

        boolean yes = args.length == 0;
        System.out.println(objects(yes ? 1 : "a"));
        System.out.println(objects(yes ? "a" : null, yes ? null : 1));
        System.out.println(objects(yes ? new String[] {"x"} : null));
        System.out.println(objects(yes ? new String[] {"x"} : "y"));

        System.out.println(ints(logged(1), logged(2), logged(3)));
        try {
            ints(logged(4), none(), logged(5));
        } catch (NullPointerException e) {
            log.append("null ");
        }
        System.out.println(log);
        int x;
        System.out.println(ints(x = 1, x, x + 1) + x);
        int[] kept = {1};
        fill(kept);
        fill(kept[0]);
        System.out.println(kept[0]);

        Base base = new Derived();
        Derived derived = new Derived();
        System.out.println(base.fixedBelow(1, 2) + base.none() + base.join("a", "b"));
        System.out.println(derived.variableBelow(1, 2) + derived.fixedBelow(new int[3]));
        System.out.println(derived.all(3));
        System.out.println(Joiner.count(1, 2) + Joiner.count());

        Method[] methods = VariableArity.class.getDeclaredMethods();
        int count = 0;
        for (int i = 0; i < methods.length; i++) {
            count += methods[i].isVarArgs() ? 1 : 0;
        }
        System.out.println(count);
    }
}
