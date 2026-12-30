import tables.CountTable;
import tables.HeldActions;
import tables.ItemTable;
import tables.MemberTable;

public class CapturedArrays {
    static int count(Object... values) {
        return values.length;
    }

    static String kind(Object value) {
        return "Object";
    }

    static String kind(Number value) {
        return "Number";
    }

    static String kind(Number[] value) {
        return "Number[]";
    }

    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;

        System.out.println(String.class.getInterfaces()[0].getEnumConstants() == null);
        System.out.println(kind(ItemTable.integers.array()));
        System.out.println(kind(ItemTable.integers.array()[1]));
        System.out.println(kind(ItemTable.texts.array()[1]));

        // The conditional expression does not unbox the element.
        Object value = isEmpty ? ItemTable.integers.array()[0] : 2.5;
        System.out.println(value);
        System.out.println((isEmpty ? ItemTable.integers.array() : null)[1]);
        int sum = 0;
        for (int item : ItemTable.integers.array()) {
            sum += item;
        }
        System.out.println(sum + ItemTable.integers.items[0]);

        withoutCast();
        for (int use = 0; use < 8; use++) {
            withCast(use);
        }
        assignments();
        members();
        wrongValues(isEmpty, null);
    }

    /** The array has the class `Object[]`, and nothing here needs another one. */
    static void withoutCast() {
        ItemTable.open.array();
        Object object = ItemTable.open.array();
        Object[] objects = ItemTable.open.array();
        System.out.println(object == objects);
        System.out.println(ItemTable.open.array() == null);
        System.out.println(ItemTable.open.array() instanceof Integer[]);
        System.out.println(count(ItemTable.open.array()));
        System.out.println(("" + ItemTable.open.array()).startsWith("[Ljava.lang.Object;"));
    }

    static void withCast(int use) {
        try {
            switch (use) {
                case 0:
                    System.out.println(ItemTable.open.array().length);
                    break;
                case 1:
                    System.out.println(ItemTable.open.array()[0]);
                    break;
                case 2:
                    Object copy = ItemTable.open.array().clone();
                    break;
                case 3:
                    for (Object item : ItemTable.open.array()) {
                        System.out.println(item);
                    }
                    break;
                case 4:
                    synchronized (ItemTable.open.array()) {
                        System.out.println("locked");
                    }
                    break;
                case 5:
                    ItemTable.open.array().hashCode();
                    break;
                case 6:
                    Number[] numbers = ItemTable.open.array();
                    break;
                default:
                    ItemTable.open.array()[0] = null;
            }
            System.out.println("no cast in use " + use);
        } catch (ClassCastException e) {
            System.out.println("cast in use " + use);
        }
    }

    static void assignments() {
        System.out.println(ItemTable.numbers.array()[0] = 7);
        ItemTable.numbers.items[1] = ItemTable.integers.items[1];
        System.out.println(ItemTable.numbers.items[0] + " " + ItemTable.numbers.items[1]);
        ItemTable.numbers.rows[1][0] = 9;
        System.out.println(ItemTable.numbers.rows[1][0] + " " + ItemTable.numbers.rows.length);
        ItemTable.numbers.rows[0] = new Integer[] {4};
        System.out.println(ItemTable.numbers.rows[0][0]);
        int uses = ItemTable.uses();
        System.out.println(ItemTable.texts.array()[0] += "x");
        System.out.println(ItemTable.texts.items[0] + " " + (ItemTable.uses() - uses));
        ItemTable.texts.items = null;
        System.out.println(ItemTable.texts.items == null);

        ++CountTable.shared.counts[0];
        System.out.println(CountTable.shared.counts[0]++);
        System.out.println(CountTable.shared.counts[0] *= 2);
        CountTable.shared.counts = new Integer[] {3};
        System.out.println(CountTable.shared.counts.length);
        ItemTable.numbers.rows[0][0] = null;
        System.out.println(ItemTable.numbers.rows[0][0]);
    }

    static void wrongValues(boolean isEmpty, Runnable other) {
        try {
            for (Runnable action : HeldActions.wrong().items) {
                System.out.println("no cast in a loop");
            }
        } catch (ClassCastException e) {
            System.out.println("cast in a loop");
        }
        try {
            Runnable[] actions = HeldActions.wrong().items.clone();
            System.out.println("no cast of a clone");
        } catch (ClassCastException e) {
            System.out.println("cast of a clone");
        }
        try {
            Runnable action =
                    (Runnable) (isEmpty ? (isEmpty ? HeldActions.wrong().value : null) : other);
            System.out.println("no cast of a conditional");
        } catch (ClassCastException e) {
            System.out.println("cast of a conditional");
        }
    }

    static void members() {
        System.out.println(MemberTable.table().members()[0].name());
        MemberTable.table().members()[0].run();
        MemberTable.actionTable().actions()[0].run();
        System.out.println(MemberTable.actionTable().actions()[0].compareTo("four"));
        System.out.println(MemberTable.actionTable().actions().length);
    }
}
