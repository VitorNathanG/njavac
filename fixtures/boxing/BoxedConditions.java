public class BoxedConditions {
    Boolean flag = true;

    static Boolean less(Integer a, Integer b) {
        System.out.println("less " + a + " " + b);
        return a < b;
    }

    static Boolean is(boolean b) {
        return b;
    }

    static String check(Boolean b) {
        try {
            if (b) {
                return "true";
            }
            return "false";
        } catch (NullPointerException e) {
            return "null";
        }
    }

    public static void main(String[] args) {
        System.out.println(check(is(true)));
        System.out.println(check(is(false)));
        System.out.println(check(null));

        Integer one = 1;
        Integer two = 2;
        if (less(one, two) && !less(two, one)) {
            System.out.println("ordered");
        }
        if (less(two, one) || less(one, two)) {
            System.out.println("one of them");
        }
        Integer i = 0;
        while (less(i, two)) {
            i++;
        }
        do {
            i--;
        } while ((Boolean) (i > 0));
        for (Integer k = 0; is(k < 3); k++) {
            System.out.println(k);
        }
        BoxedConditions o = new BoxedConditions();
        System.out.println(o.flag ? "set" : "clear");
        o.flag = !o.flag;
        System.out.println(o.flag ? "set" : "clear");

        boolean b = is(true) ? is(false) : is(true);
        System.out.println(b);
        if (is(true) ? is(true) : b) {
            System.out.println("nested");
        }
        if ((is(true))) {
            System.out.println("parentheses");
        }
        Boolean[] flags = {true, false};
        System.out.println(flags[0] && flags[1]);
        System.out.println(b = flags[0]);

        // Both results of the operand assign the variable.
        int x;
        if ((Boolean) ((x = 3) > 2)) {
            System.out.println(x);
        }
        System.out.println(x);
        int y;
        if (is(true) && (y = 4) > 3) {
            System.out.println(y);
        }
    }
}
