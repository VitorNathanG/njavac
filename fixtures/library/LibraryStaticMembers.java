public class LibraryStaticMembers {
    static int step(int value) {
        System.out.print("step " + value + " ");
        return value;
    }

    public static void main(String[] args) {
        byte b = 7;
        char c = 'q';
        long l = 1L << 40;
        System.out.println(Math.max(1, 2) + " " + Math.max(1, 2L) + " " + Math.max(b, 2.5f));
        System.out.println(Math.abs(-3) + Math.abs(-3.5) + Math.sqrt(b));
        System.out.println(Math.floorMod(-7, 3) + " " + Math.addExact(l, c));
        System.out.println(Math.max(step(1), Math.min(step(2), step(3))));
        System.out.println(Integer.parseInt("-42") + Integer.parseInt("ff", 16));
        System.out.println(Integer.toHexString(c) + Integer.toString(5) + Integer.toString(5, 2));
        System.out.println(Integer.bitCount(255) + " " + Long.numberOfTrailingZeros(l));
        System.out.println(Long.compare(l, 3) + " " + Long.toString(l) + " " + Long.MIN_VALUE);
        System.out.println(Character.isDigit('5') + " " + Character.isLetter(c));
        System.out.println(Character.toUpperCase(c));
        System.out.println(Character.toUpperCase(97));
        System.out.println(Character.getNumericValue('7') + " " + Character.MAX_RADIX);
        System.out.println(Double.compare(0.0, -0.0) + " " + Double.isNaN(Double.NaN));
        System.out.println(Double.parseDouble("1e3") + " " + Double.MAX_VALUE);
        System.out.println(Double.doubleToLongBits(1.5) + " " + Float.floatToIntBits(b));
        System.out.println(Boolean.parseBoolean("TRUE") ? "yes" : "no");
        System.out.println(String.valueOf(c) + String.valueOf(true) + String.valueOf(2.5));
        System.err.println("error " + Math.PI);
        System.err.print(l);
        System.err.println();
        if (Character.isWhitespace(' ') && !Character.isWhitespace(c)) {
            System.out.println("white");
        }
        for (int i = Integer.MAX_VALUE - 1; i > 0; i++) {
            System.out.println(i);
        }
        Integer boxed = Integer.valueOf(1000);
        System.out.println(boxed.intValue() + boxed.hashCode() + " " + boxed);
        System.out.println(boxed.equals(Integer.valueOf(1000)) + " " + (boxed == boxed));
        System.out.println(boxed.compareTo(Integer.valueOf(7)));
    }
}
