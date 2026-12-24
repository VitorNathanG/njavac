public class BoxedAssignments {
    static Integer number = 127;
    static final Integer SHARED = 1;
    static Object[] objects = {1, 'c', 2.5, 3L, 4f, true, null, "s"};
    static Long[][] rows = {{1L}, {2L, null}};
    Character letter = 97;
    final Byte small = 'b';

    static Object object(int i) {
        return i;
    }

    static Number number(boolean b) {
        if (b) {
            return 1.5;
        }
        return (short) 7;
    }

    static Short narrowed() {
        return 'a';
    }

    static long widened(Integer i) {
        return i;
    }

    static double promoted(Character c) {
        return c;
    }

    static String kind(Object o) {
        return o instanceof Boolean ? "Boolean"
            : o instanceof Byte ? "Byte"
            : o instanceof Short ? "Short"
            : o instanceof Character ? "Character"
            : o instanceof Integer ? "Integer"
            : o instanceof Long ? "Long"
            : o instanceof Float ? "Float"
            : o instanceof Double ? "Double"
            : "other";
    }

    static void show(Object o) {
        System.out.println(kind(o) + " " + o);
    }

    public static void main(String[] args) {
        for (int i = 0; i < objects.length; i++) {
            show(objects[i]);
        }
        System.out.println(rows[0][0] + rows[1][0]);
        System.out.println(rows[1][1]);
        BoxedAssignments o = new BoxedAssignments();
        show(o.letter);
        show(o.small);
        show(object(300));
        show(number(true));
        show(number(false));
        show(narrowed());
        System.out.println(widened(number));
        System.out.println(promoted(o.letter));

        Integer low = 127;
        Integer sameLow = 127;
        Integer high = 128;
        Integer sameHigh = 128;
        System.out.println(low == sameLow);
        System.out.println(low == number);
        System.out.println(high == sameHigh);
        System.out.println(high.equals(sameHigh));

        Byte b = -128;
        Short s = 32767;
        Character c = 65535;
        Boolean z = !false;
        Comparable comparable = 'x';
        java.io.Serializable serializable = 9L;
        show(b);
        show(s);
        System.out.println((int) c);
        show(z);
        show(comparable);
        show(serializable);

        int i = low;
        float f = low;
        long l = c;
        int sum = i = high = 5;
        System.out.println(i + " " + f + " " + l + " " + sum + " " + high);
        Short fromByte = (byte) 1;
        Character alsoFromByte = (byte) 65;
        System.out.println(fromByte + " " + alsoFromByte);
        byte[] bytes = {b, (Byte) (byte) 3};
        System.out.println(bytes[0] + bytes[1]);
        // A variable of a wrapper class is no constant.
        final Integer k = 5;
        System.out.println("" + k == "5");
        System.out.println(SHARED);
    }
}
