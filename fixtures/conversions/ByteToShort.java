// Widening `byte` to `short` is a no-op on the JVM operand stack, while
// narrowing `double` through `byte` to `short` requires both `d2i` and `i2b`.
public class ByteToShort {
    public static void main(String[] args) {
        byte b = -42;
        double d1 = 200.9;
        double d2 = 40000.5;
        short s1 = b;
        short s2 = (short) b;
        short s3 = (short) ((byte) d1);
        short s4 = (short) ((byte) d2);
        byte b2 = b;
        System.out.println(s1);
        System.out.println(s2);
        System.out.println(s3);
        System.out.println(s4);
        System.out.println(b2);
    }
}
