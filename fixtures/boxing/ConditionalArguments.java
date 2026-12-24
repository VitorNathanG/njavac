public class ConditionalArguments {
    static String select(int i) {
        return "int " + i;
    }

    static String select(Object o) {
        return (o instanceof Integer ? "Integer " : o instanceof Long ? "Long " : "Object ") + o;
    }

    static String text(CharSequence s) {
        return "" + s;
    }

    static String many(long l, CharSequence s, double d, Comparable c, Object o) {
        return l + " " + s + " " + d + " " + c + " " + o;
    }

    static String only(Object o) {
        return " " + o;
    }

    public static void main(String[] args) {
        boolean yes = args.length == 0;
        boolean no = !yes;
        Integer one = 1;
        System.out.println(select(yes ? 1 : one));
        System.out.println(select(yes ? 1 : "a"));
        System.out.println(select(no ? 1 : "a"));
        System.out.println(select(yes ? one : null));
        System.out.println(select((no ? "a" : yes ? (2) : new Object())));
        System.out.println(text(yes ? "s" : new StringBuilder("b")));
        System.out.println(text(no ? "s" : new StringBuilder("b")));
        System.out.println(many(one, yes ? "a" : new StringBuilder("b"), 2, no ? "s" : 3, yes ? null : 4));
        System.out.println(select(true ? "a" : 1));
        System.out.println(select(false ? "a" : 1));
        System.out.println(text(true ? "a" : null));
        System.out.println(only(yes ? 1 : true) + only(no ? 1 : true));

        StringBuilder builder = new StringBuilder();
        builder.append(yes ? 1 : "a").append(yes ? 'c' : one).append(yes ? 'd' : null);
        System.out.println(builder);
        System.out.println(String.valueOf(no ? 'q' : "r"));
        System.out.println(new Object().equals(yes ? 1 : "a"));
        Object kept = "a";
        System.out.println(select(yes ? no ? 1 : 2L : kept));
        System.out.println(select(yes ? yes ? one : one : kept));
        System.out.println(Math.max(yes ? one : one, 2L));
    }
}
