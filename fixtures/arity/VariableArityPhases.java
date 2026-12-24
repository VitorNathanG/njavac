public class VariableArityPhases {
    static String first(Object o) {
        return "Object";
    }

    static String first(int... all) {
        return "int...";
    }

    static String narrow(int... all) {
        return "int...";
    }

    static String narrow(long... all) {
        return "long...";
    }

    static String more(int first, int... rest) {
        return "int, int...";
    }

    static String more(int first, long... rest) {
        return "int, long...";
    }

    static String more(int first, int second, int third, int... rest) {
        return "int, int, int, int...";
    }

    static String nested(Object... all) {
        return "Object...";
    }

    static String nested(Object[]... all) {
        return "Object[]...";
    }

    static String mixed(double first, Object... rest) {
        return "double, Object...";
    }

    static String mixed(int first, String... rest) {
        return "int, String...";
    }

    interface First {
        String either(int... all);
    }

    interface Second {
        String either(int[] all);
    }

    interface Third {
        String either(int... all);
    }

    static abstract class All implements First, Second, Third {
    }

    static class Some extends All {
        public String either(int[] all) {
            return "" + all.length;
        }
    }

    public static void main(String[] args) {
        System.out.println(first(1));
        System.out.println(first());
        System.out.println(first(1, 2));
        System.out.println(narrow());
        System.out.println(narrow(1));
        System.out.println(narrow(1L));
        System.out.println(more(1));
        System.out.println(more(1, 2));
        System.out.println(more(1, 2L));
        System.out.println(nested());
        System.out.println(nested(null));
        System.out.println(nested(new Object[0], new Object[0]));
        System.out.println(nested(new Object[0], 1));
        System.out.println(mixed(1, "a"));
        System.out.println(mixed(1L, "a"));
        System.out.println(mixed(1, 2));
        System.out.println(mixed(1));
        All all = new Some();
        System.out.println(all.either(1, 2) + all.either());
    }
}
