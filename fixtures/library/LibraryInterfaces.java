import static java.lang.CharSequence.compare;

public class LibraryInterfaces {
    static CharSequence text(String value) {
        System.out.print("text " + value + " ");
        return value;
    }

    static java.util.random.RandomGenerator generator() {
        return new java.util.Random(7);
    }

    static long check(java.util.zip.Checksum sum, byte[] data) {
        sum.update(data);
        sum.update(5);
        sum.update(data, 1, 2);
        return sum.getValue();
    }

    public static void main(String[] args) {
        CharSequence builder = new StringBuilder("builder");
        System.out.println(builder.length() + " " + builder.charAt(2) + builder.isEmpty());
        System.out.println(builder.subSequence(1, 4).toString() + builder);
        System.out.println(text("abc").hashCode() + " " + text("abc").equals("abc"));
        System.out.println(builder.equals(builder) + " " + builder.equals(null));
        System.out.println(CharSequence.compare("a", "b") + compare(text("b"), text("a")));
        System.out.println(generator().nextLong(1L << 40, 1L << 41) + generator().nextInt(3, 9));
        byte[] data = {1, 2, 3};
        System.out.println(check(new java.util.zip.CRC32(), data));
        System.out.println(check(new java.util.zip.Adler32(), data));
        System.out.println(java.io.ObjectStreamConstants.STREAM_VERSION);
        System.out.println(java.io.ObjectOutputStream.TC_NULL);
        Runnable thread = new Thread();
        thread.run();
        CharSequence missing = null;
        System.out.println(missing.length());
    }
}
