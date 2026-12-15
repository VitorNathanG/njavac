// Regression: retain accepted implicit narrowing boundaries without admitting out-of-range wrapping.
public class ImplicitNarrowingRange {
    public static void main(String[] args) {
        byte byteLow = -128;
        byte byteHigh = 127;
        short shortLow = -32768;
        short shortHigh = 32767;
        char charLow = 0;
        char charHigh = 65535;

        byte assigned;
        assigned = 127;
        byte folded = ((64 + 63));

        char charFromByte = (byte) 127;
        byte byteFromShort = (short) 127;
        char charFromShort = (short) 0;
        byte byteFromChar = (char) 127;
        short shortFromChar = (char) 32767;

        byte identity = byteHigh;
        short widened = identity;
        byte fromLong = (int) 127L;
        byte fromDouble = (int) 127.9;
        byte shiftedLeft = (int) (1L << 0L);
        byte shiftedRight = (int) (1L >> 0L);
        byte shiftedUnsigned = (int) (1L >>> 0);

        byte explicitWrap = (byte) 128;
        byte compoundWrap = 0;
        compoundWrap += 128;

        System.out.println(byteLow);
        System.out.println(byteHigh);
        System.out.println(shortLow);
        System.out.println(shortHigh);
        System.out.println(charLow);
        System.out.println(charHigh);
        System.out.println(assigned);
        System.out.println(folded);
        System.out.println(charFromByte);
        System.out.println(byteFromShort);
        System.out.println(charFromShort);
        System.out.println(byteFromChar);
        System.out.println(shortFromChar);
        System.out.println(identity);
        System.out.println(widened);
        System.out.println(fromLong);
        System.out.println(fromDouble);
        System.out.println(shiftedLeft);
        System.out.println(shiftedRight);
        System.out.println(shiftedUnsigned);
        System.out.println(explicitWrap);
        System.out.println(compoundWrap);
    }
}
