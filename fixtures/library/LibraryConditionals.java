public class LibraryConditionals {
    static Integer five = Integer.valueOf(5);
    static Number number = Double.valueOf(2.5);
    static Object object = "object";
    static Integer[] fives = {five};
    static Number[] numbers = {number, five};
    static Object[] objects = {object, number, five};

    static Number pick(boolean a, boolean b) {
        return a ? five : b ? number : five;
    }

    static Object nested(boolean a, boolean b) {
        return a ? b ? five : number : b ? object : number;
    }

    static Object[] arrays(boolean a, boolean b) {
        return a ? b ? fives : numbers : b ? objects : fives;
    }

    static String show(Object value) {
        return "<" + value + ">";
    }

    static int length(Object[] values) {
        return values.length;
    }

    static void all(boolean a, boolean b) {
        System.out.println(pick(a, b) + show(nested(a, b)) + arrays(a, b).length);
        System.out.println(show(a ? b ? number : five : object) + show(a ? null : five));
        System.out.println((a ? five : number).intValue() + (b ? number : five).hashCode());
        System.out.println((a ? five : b ? five : number).toString());
        System.out.println((a ? b ? fives : numbers : objects).length);
        System.out.println((a ? numbers : b ? fives : numbers)[0].doubleValue());
        System.out.println(length(a ? fives : b ? numbers : objects));
        Number local = a ? five : number;
        Object[] array = b ? fives : numbers;
        array = a ? b ? fives : fives : array;
        System.out.println(local + " " + array[0]);
        System.out.println((a ? five : number) == (b ? number : five));
        StringBuilder text = a ? new StringBuilder("new") : null;
        text = text == null ? new StringBuilder(b ? "b" : "not b") : text;
        System.out.println((b ? text : text.append("+")).append("!").length());
        Comparable order = five;
        System.out.println(order);
        Throwable problem = a ? new Throwable("thrown") : b ? new RuntimeException("run") : new Exception();
        System.out.println(problem.getMessage() + " " + (problem != null ? problem : null));
    }

    public static void main(String[] args) {
        for (int i = 0; i < 4; i++) {
            all(i % 2 == 0, i < 2);
        }
    }
}
