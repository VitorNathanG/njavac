public class BoxedCasts {
    static int count;

    static Object next() {
        count++;
        return count;
    }

    static String unbox(Object o) {
        try {
            long value = (long) o;
            return "long " + value;
        } catch (ClassCastException e) {
            return "ClassCastException";
        } catch (NullPointerException e) {
            return "NullPointerException";
        }
    }

    public static void main(String[] args) {
        Object o = 5;
        System.out.println((int) o + 1);
        System.out.println((long) (int) o);
        System.out.println((double) (Integer) o);
        System.out.println((long) (Integer) o);
        System.out.println(unbox((Object) 5L));
        System.out.println(unbox(o));
        System.out.println(unbox(null));

        Number n = 2.5;
        Comparable c = 'q';
        java.io.Serializable s = true;
        System.out.println((double) n);
        System.out.println((char) c);
        System.out.println((boolean) s ? "yes" : "no");
        System.out.println((char) ((char) c + 1));

        System.out.println((int) next() + (int) next() * 10);
        System.out.println(count);

        Object boxed = (Object) 7;
        Number number = (Number) 8;
        Integer integer = (Integer) 9;
        Byte small = (Byte) (byte) 10;
        System.out.println(boxed + " " + number + " " + integer + " " + small);
        System.out.println((Object) 1 == (Object) 1);
        System.out.println((Integer) 1 == 1L);
        System.out.println((Object) 'a' instanceof Character);
        System.out.println((Boolean) true && (boolean) (Boolean) (count == 2));
    }
}
