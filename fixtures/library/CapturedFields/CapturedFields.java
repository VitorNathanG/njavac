import slots.Counter;
import slots.Limited;
import slots.Slot;

public class CapturedFields {
    static int one() {
        System.out.println("right operand");
        return 1;
    }

    static String text() {
        System.out.println("right operand");
        return "a";
    }

    static String kind(Object value) {
        return "Object";
    }

    static String kind(CharSequence value) {
        return "CharSequence";
    }

    static String kind(String value) {
        return "String";
    }

    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;

        System.out.println(Slot.numbers().value = 5);
        System.out.println(Slot.text().value = null);
        System.out.println(Slot.text().value += "a");
        Slot.shared.value += "a";
        System.out.println(Slot.shared.value);
        System.out.println(Slot.numbers().value += "a");
        System.out.println((Slot.string().value += "a") + "b");
        System.out.println("uses " + Slot.uses());

        Limited.shared.limit = isEmpty ? (args == null ? null : 7) : null;
        System.out.println(Limited.shared.limit);
        Number number = Limited.shared.limit = 8;
        System.out.println(number + " " + Limited.shared.limit);
        Limited.shared.value = Slot.polluted().value;
        System.out.println("stored");

        System.out.println(kind(Slot.numbers().value = 5));
        System.out.println(kind(Slot.text().value += "a"));
        System.out.println(kind(Slot.string().value = null));

        try {
            Slot.none().value = one();
        } catch (NullPointerException e) {
            System.out.println("no slot");
        }
        try {
            Slot.none().value += text();
        } catch (NullPointerException e) {
            System.out.println("no slot");
        }

        updates();
    }

    static void updates() {
        // The field has the type of the bound in its class file.
        System.out.println(++Counter.next().count);
        System.out.println(Counter.next().count += 2);
        Counter.next().count <<= 1L;
        System.out.println(Counter.shared.count + " uses " + Counter.uses());

        // The field has the type `Object` in its class file.
        System.out.println(Counter.next().value++);
        System.out.println(Counter.next().value-- - 1);
        int value = Counter.shared.value *= 3;
        System.out.println(value + " " + Counter.shared.value + " uses " + Counter.uses());

        try {
            Counter.missing().count += one();
        } catch (NullPointerException e) {
            System.out.println("no counter");
        }
        Counter.shared.count = null;
        try {
            --Counter.shared.count;
        } catch (NullPointerException e) {
            System.out.println("no count");
        }
        System.out.println(Counter.shared.count);
    }
}
