public class LibraryConstants {
    static final int LARGE = Integer.MAX_VALUE;
    static final long BELOW = Long.MIN_VALUE + 1;
    static final String TEXT = "max " + Byte.MAX_VALUE + Character.MAX_VALUE;
    static final boolean SAME = Float.MIN_VALUE == Double.MIN_VALUE;
    final double half = Math.PI / 2;

    static String name(int value) {
        switch (value) {
            case Integer.MAX_VALUE:
                return "largest";
            case Integer.MIN_VALUE:
                return "smallest";
            case Byte.MAX_VALUE:
            case Byte.MAX_VALUE + 1:
                return "byte";
            case Character.MIN_RADIX:
                return "radix";
            default:
                return "other";
        }
    }

    static Integer nothing() {
        System.out.print("called ");
        return null;
    }

    public static void main(String[] args) {
        System.out.println(LARGE + " " + BELOW + " " + TEXT.length() + SAME);
        System.out.println(new LibraryConstants().half);
        System.out.println(name(Integer.MAX_VALUE) + name(-Integer.MAX_VALUE - 1) + name(128));
        System.out.println(name(2) + name(3));
        byte b = Byte.MIN_VALUE;
        short s = Short.MAX_VALUE;
        char c = Character.MAX_VALUE;
        b = Byte.MAX_VALUE;
        System.out.println(b + s + c);
        final int bits = Integer.SIZE;
        byte narrowed = bits;
        System.out.println(narrowed + Long.BYTES);
        System.out.println(Double.NaN == Double.NaN);
        System.out.println(Double.POSITIVE_INFINITY + " " + Float.NEGATIVE_INFINITY);
        while (Integer.SIZE == 32) {
            break;
        }

        // The expression before a constant is evaluated.
        System.out.println(nothing().MAX_VALUE);
        System.out.println(nothing().MIN_VALUE + nothing().SIZE);
        Integer none = null;
        System.out.println(none.MAX_VALUE + none.parseInt("12"));
        System.out.println(nothing().toBinaryString(5));
        nothing().parseInt("3");
        Math math = null;
        System.out.println(math.abs(-4) + " " + math.E);
    }
}
