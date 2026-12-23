import java.io.Serializable;
import java.math.BigInteger;
import java.util.*;
import java.util.logging.Level;
import java.util.zip.CRC32;

public class JdkPackages {
    static final int LIMIT = java.util.zip.Deflater.BEST_COMPRESSION + java.sql.Types.INTEGER;
    static final String SEPARATORS = java.util.jar.JarFile.MANIFEST_NAME + LIMIT;

    static Serializable pick(boolean first, int[] a, long[] b) {
        return first ? a : b;
    }

    static Cloneable copyable(boolean first, Date date, byte[] bytes) {
        Cloneable result = date;
        if (!first) {
            result = bytes;
        }
        return result;
    }

    public static void main(String[] args) {
        System.out.println(LIMIT);
        System.out.println(SEPARATORS);
        switch (args.length + 9) {
            case java.util.zip.Deflater.BEST_COMPRESSION:
                System.out.println("best");
        }

        Random random = new Random(42);
        System.out.println(random.nextInt() + random.nextInt(10));
        BitSet bits = new BitSet();
        bits.set(3);
        bits.set(5, 9);
        System.out.println(bits + " " + bits.cardinality());
        CRC32 crc = new CRC32();
        crc.update(new byte[] {1, 2, 3});
        System.out.println(crc.getValue());
        BigInteger big = new BigInteger("123456789012345678901234567890");
        System.out.println(big.multiply(BigInteger.TEN).add(big));
        System.out.println(Level.WARNING.intValue() + Level.INFO.getName());
        System.out.println(new java.sql.Timestamp(5L).getTime());
        System.out.println(new Date(1234L).getTime());
        StringJoiner joiner = new StringJoiner(", ", "<", ">");
        System.out.println(joiner.add("a").add("b").toString());
        System.out.println(java.util.Objects.hashCode(null) + java.lang.Math.max(1, 2));

        System.out.println(pick(args.length == 0, new int[2], null) == null);
        System.out.println(copyable(true, new Date(1L), new byte[1]) == null);
    }
}
