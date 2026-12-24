public class BoxedConditionals {
    static Integer none;

    static void show(Object o) {
        System.out.println(o instanceof Integer ? "Integer " + o
            : o instanceof Double ? "Double " + o
            : o instanceof Character ? "Character " + o
            : o instanceof Long ? "Long " + o
            : "" + o);
    }

    static Object either(boolean b) {
        return b ? 1 : "text";
    }

    static Integer nested(int n) {
        return n == 0 ? null : n == 1 ? 1 : n == 2 ? none : (Integer) 200;
    }

    static Number number(boolean b, Integer i, Double d) {
        return b ? i : d;
    }

    static String unboxed(boolean b) {
        try {
            Integer value = b ? 1 : none;
            return "" + value;
        } catch (NullPointerException e) {
            return "NullPointerException";
        }
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        show(either(yes));
        show(either(!yes));
        for (int i = 0; i < 4; i++) {
            show(nested(i));
        }
        // Two numeric operands are promoted, also if the result is boxed.
        Integer one = 1;
        Double two = 2.0;
        show(number(yes, one, two));
        System.out.println(unboxed(yes));
        System.out.println(unboxed(!yes));

        // Equal wrapper classes are not unboxed.
        Integer big = 1000;
        Integer same = yes ? big : one;
        System.out.println(same == big);
        same = yes ? none : one;
        System.out.println(same);

        Object o = yes ? 'a' : 0;
        show(o);
        o = yes ? 'a' : one;
        show(o);
        o = yes ? (Object) 'a' : one;
        show(o);
        o = yes ? 1 : 2L;
        show(o);
        Object[] array = {yes ? 1 : null, yes ? null : 2};
        show(array[0]);
        show(array[1]);

        long wide = yes ? one : 2L;
        System.out.println(wide);
        System.out.println((yes ? 5 : null) + 1);
        System.out.println((int) (yes ? one : null));
        System.out.println("" + (yes ? !yes ? one : null : 5));
        System.out.println("" + (yes ? null : 5));
        Comparable comparable = yes ? "s" : 3;
        System.out.println(comparable);
        Runnable runnable = yes ? null : new Thread();
        System.out.println(runnable);
        System.out.println((yes ? big : one) == big);
        System.out.println((yes ? big : one) == 1000);
    }
}
