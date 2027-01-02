import beside.Values;

public class CaptureBesideUse {
    static Object field = Values.pair(Values.ofText().num, Values.plain("x"));

    public static void main(String[] args) {
        Object key = new Values.Key();
        Object number = 5;

        // Each type with the wildcard could make the argument a subtype of another parameter.
        System.out.println(field);
        System.out.println(Values.pair(Values.ofText().num, Values.plain("x")));
        System.out.println(Values.pair(Values.plain("x"), Values.ofText().num));
        System.out.println(Values.ofText().num.over(Values.plain("x")));
        System.out.println(Values.pair(Values.ofKey().task, new Values.Text(new Values.Key()).name));
        System.out.println(Values.ofText().num == (Object) Values.plain("x"));
        Object first = Values.plain("x"), middle = Values.ofText().num, last = Values.plain("x");
        System.out.println(first + " " + last);
        Object[] elements = {Values.plain("x"), Values.ofText().num, Values.plain("x")};
        System.out.println(elements[0] + " " + elements[2]);
        for (Object num = Values.ofText().num; num != null; num = null, System.out.println(Values.plain("x"))) {
            System.out.println(Values.plain("x"));
        }
        System.out.println(Values.pair(Values.ofText().num, new Object() {
            final String inner = Values.plain("x");

            String inner() {
                return inner;
            }
        }.inner()));

        // The cast and the test could succeed for each object, and the cast to `long` could take an
        // `Integer`.
        try {
            System.out.println(Values.pair(Values.ofObject().task, (Values.Runs) key));
        } catch (ClassCastException e) {
            System.out.println("no Runs");
        }
        Object task = Values.ofObject().task, isRuns = key instanceof Values.Runs;
        System.out.println(isRuns);
        try {
            System.out.println(Values.pair(Values.ofObject().ints, (long) number));
        } catch (ClassCastException e) {
            System.out.println("no Long");
        }

        // The value could have the members of the class `Base`.
        System.out.println(Values.pair(Values.val().value.over("x"), Values.ofOwn().bases));

        // The exception of one inherited method could be a subtype of the one of the other.
        System.out.println(Values.pair(Values.ofException().lates, Values.both().go()));
    }
}
