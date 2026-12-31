import held.Held;
import held.Near;
import java.util.List;

public class ArraysAsBounds {
    static String over(Object value) {
        return "Object";
    }

    static String over(int[] value) {
        return "int[]";
    }

    static String over(Object[] value) {
        return "Object[]";
    }

    static String over(Integer[] value) {
        return "Integer[]";
    }

    static int count(int[] items) {
        return items.length;
    }

    static int[] result() {
        return Held.integers().get();
    }

    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        System.out.println(Held.integers().get().length);
        System.out.println(Held.integers().value.length);
        System.out.println(Held.integers().values[0].length + Held.integers().values.length);
        System.out.println((isEmpty ? Held.integers().get() : null).length);
        System.out.println(count(Held.integers().get()) + result()[1]);
        System.out.println(over(Held.integers().get()));
        System.out.println(over(Held.texts().get()));
        System.out.println(over(Near.numbers().get()));
        System.out.println(over(Near.objects().get()));

        int[] items = Held.integers().get();
        System.out.println(items[2]);
        int sum = 0;
        for (int item : Held.integers().get()) {
            sum += item;
        }
        for (long item : isEmpty ? Held.integers().get() : null) {
            sum += item;
        }
        for (int[] row : Held.grid().get()) {
            sum += row.length;
        }
        System.out.println(sum);
        for (String text : Held.texts().get()) {
            System.out.println(text.length());
        }
        for (List list : Held.lists().get()) {
            System.out.println(list.size());
        }

        Object copy = Held.texts().get().clone();
        System.out.println(((String[]) copy)[1]);
        System.out.println(Held.integers().get().equals(copy));
        Cloneable cloneable = Held.integers().get();
        Object[] rows = Held.grid().get();
        System.out.println(rows.length + ((int[]) cloneable).length);
        System.out.println(Held.integers().get() instanceof int[]);
        System.out.println(Held.integers().get() == items);

        Held.integers().put(null);
        Held.integers().value = null;
        Held.integers().values[1] = null;
        System.out.println(Held.integers().kind());
        System.out.println(Held.integers().kind(null, null));
        System.out.println(Held.grid().kind());

        for (Object item : Near.integers().all(null, null)) {
            System.out.println(item);
        }
        System.out.println(Near.integers().all(null, null, null).clone().length);
        System.out.println(Near.comparables().all(null, null)[1]);
        System.out.println((isEmpty ? Near.integers().all(null, null) : new Integer[1]).length);

        try {
            System.out.println(Held.wrong().get().length);
        } catch (ClassCastException e) {
            System.out.println("no array");
        }
        try {
            for (int item : Held.wrong().value) {
                System.out.println(item);
            }
        } catch (ClassCastException e) {
            System.out.println("no array to iterate over");
        }
        Object wrong = Held.wrong().get();
        System.out.println(wrong);
    }
}
