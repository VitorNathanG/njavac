public class LibraryCasts {
    static final String CONSTANT = (String) "constant " + 1;

    static Object[] values() {
        return new Object[] {
            "text", new StringBuilder("builder"), Integer.valueOf(5), new int[] {1, 2},
            new String[] {"a", "b"}, new Thread(), new LibraryCasts(), null, new long[2][3],
        };
    }

    static String kind(Object value) {
        if (value instanceof String) {
            return "string " + ((String) value).length();
        } else if (value instanceof Number && !(value instanceof Long)) {
            return "number " + ((Number) value).intValue();
        } else if (value instanceof CharSequence) {
            return "characters " + ((CharSequence) value).charAt(0);
        } else if (value instanceof int[]) {
            return "numbers " + ((int[]) value)[1];
        } else if (value instanceof Object[]) {
            return "objects " + ((Object[]) value).length;
        }
        return value instanceof Runnable ? "runnable" : value == null ? "null" : "other";
    }

    static String overloaded(Object value) {
        return "object";
    }

    static String overloaded(String value) {
        return "string";
    }

    public static void main(String[] args) {
        Object[] values = values();
        int runnables = 0;
        for (int i = 0; i < values.length; i++) {
            boolean isCloneable = values[i] instanceof Cloneable;
            System.out.println(kind(values[i]) + " " + isCloneable + (values[i] instanceof Object));
            runnables += values[i] instanceof Runnable ? 1 : 0;
        }
        System.out.println(runnables + CONSTANT + (CONSTANT == (String) "constant 1"));
        System.out.println(overloaded("a") + overloaded((Object) "a") + overloaded((String) null));
        System.out.println(((LibraryCasts) values[6]).getName((long[][]) values[8]));
        String text = (String) (args.length == 0 ? values[0] : values[1]);
        System.out.println(text + (String) values[7] + (Object) text);
        Runnable runnable = (Runnable) values[5];
        CharSequence characters = text;
        System.out.println(runnable == characters);
        System.out.println(runnable == values[5] ? "same" : "different");
        while (!(values[0] instanceof Integer)) {
            values[0] = values[2];
        }
        System.out.println(kind(values[0]));
        Object[] narrow = (String[]) values[4];
        System.out.println(narrow instanceof Comparable[]);
        Cloneable numbers = (int[]) values[3];
        System.out.println(numbers.equals(values[3]) + " " + (numbers == values[3]));
        System.out.println((Integer) values[1]);
    }

    String getName(long[][] rows) {
        return "rows " + rows.length + rows[1].length;
    }
}
