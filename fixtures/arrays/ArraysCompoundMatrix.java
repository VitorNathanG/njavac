public class ArraysCompoundMatrix {
    static byte b = 11;
    static short s = -23;
    static char c = 7;
    static int i = 35;
    static long l = 67L;
    static float f = 1.5f;
    static double d = -2.25;

    static void byteElements() {
        byte[] a = new byte[2];
        byte r;
        a[0] = -53; a[0] += b; a[1] = -53; r = (a[1] += b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] += i; a[1] = -53; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] += l; a[1] = -53; r = (a[1] += l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] += d; a[1] = -53; r = (a[1] += d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] -= b; a[1] = -53; r = (a[1] -= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] -= i; a[1] = -53; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -98; a[0] -= l; a[1] = -98; r = (a[1] -= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] -= d; a[1] = -53; r = (a[1] -= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] *= b; a[1] = -53; r = (a[1] *= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] *= i; a[1] = -53; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] *= l; a[1] = -53; r = (a[1] *= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] *= d; a[1] = -53; r = (a[1] *= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] /= b; a[1] = -53; r = (a[1] /= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] /= i; a[1] = -53; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] /= l; a[1] = -53; r = (a[1] /= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] /= d; a[1] = -53; r = (a[1] /= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] %= b; a[1] = -53; r = (a[1] %= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] %= i; a[1] = -53; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 120; a[0] %= 35L; a[1] = 120; r = (a[1] %= 35L); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] %= d; a[1] = -53; r = (a[1] %= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] &= b; a[1] = 98; r = (a[1] &= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] &= i; a[1] = -53; r = (a[1] &= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] &= l; a[1] = 98; r = (a[1] &= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 64; a[0] |= b; a[1] = 64; r = (a[1] |= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] |= i; a[1] = -53; r = (a[1] |= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] |= l; a[1] = 98; r = (a[1] |= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] ^= b; a[1] = -53; r = (a[1] ^= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] ^= i; a[1] = -53; r = (a[1] ^= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] ^= l; a[1] = 98; r = (a[1] ^= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] <<= b; a[1] = -53; r = (a[1] <<= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] <<= i; a[1] = -53; r = (a[1] <<= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] <<= l; a[1] = -53; r = (a[1] <<= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>= b; a[1] = -53; r = (a[1] >>= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>= 27; a[1] = -53; r = (a[1] >>= 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>= l; a[1] = -53; r = (a[1] >>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>>= (byte) 27; a[1] = -53; r = (a[1] >>>= (byte) 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>>= 27; a[1] = -53; r = (a[1] >>>= 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -53; a[0] >>>= 27L; a[1] = -53; r = (a[1] >>>= 27L); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void shortElements() {
        short[] a = new short[2];
        short r;
        a[0] = -12345; a[0] += s; a[1] = -12345; r = (a[1] += s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] += i; a[1] = -12345; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] += l; a[1] = -12345; r = (a[1] += l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] += f; a[1] = -12345; r = (a[1] += f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] -= s; a[1] = -12345; r = (a[1] -= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] -= i; a[1] = -12345; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -98; a[0] -= l; a[1] = -98; r = (a[1] -= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] -= f; a[1] = -12345; r = (a[1] -= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] *= s; a[1] = -12345; r = (a[1] *= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] *= i; a[1] = -12345; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] *= l; a[1] = -12345; r = (a[1] *= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] *= f; a[1] = -12345; r = (a[1] *= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] /= s; a[1] = -12345; r = (a[1] /= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] /= i; a[1] = -12345; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] /= l; a[1] = -12345; r = (a[1] /= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] /= f; a[1] = -12345; r = (a[1] /= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] %= s; a[1] = -12345; r = (a[1] %= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] %= i; a[1] = -12345; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] %= l; a[1] = -12345; r = (a[1] %= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] %= f; a[1] = 1234; r = (a[1] %= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] &= s; a[1] = -12345; r = (a[1] &= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] &= i; a[1] = -12345; r = (a[1] &= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] &= l; a[1] = 98; r = (a[1] &= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] |= s; a[1] = -12345; r = (a[1] |= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] |= i; a[1] = -12345; r = (a[1] |= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] |= l; a[1] = 98; r = (a[1] |= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] ^= s; a[1] = -12345; r = (a[1] ^= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] ^= i; a[1] = -12345; r = (a[1] ^= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 98; a[0] ^= l; a[1] = 98; r = (a[1] ^= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] <<= s; a[1] = -12345; r = (a[1] <<= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] <<= i; a[1] = -12345; r = (a[1] <<= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] <<= l; a[1] = -12345; r = (a[1] <<= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>= s; a[1] = -12345; r = (a[1] >>= s); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>= 27; a[1] = -12345; r = (a[1] >>= 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>= l; a[1] = -12345; r = (a[1] >>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>>= (short) 27; a[1] = -12345; r = (a[1] >>>= (short) 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>>= 27; a[1] = -12345; r = (a[1] >>>= 27); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345; a[0] >>>= 27L; a[1] = -12345; r = (a[1] >>>= 27L); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void charElements() {
        char[] a = new char[2];
        char r;
        a[0] = '\u8a55'; a[0] += c; a[1] = '\u8a55'; r = (a[1] += c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] += i; a[1] = '\u8a55'; r = (a[1] += i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] += l; a[1] = '\u8a55'; r = (a[1] += l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] += d; a[1] = '\u8a55'; r = (a[1] += d); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] -= c; a[1] = '\u8a55'; r = (a[1] -= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] -= i; a[1] = '\u8a55'; r = (a[1] -= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] -= l; a[1] = '\u8a55'; r = (a[1] -= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] -= d; a[1] = '\u8a55'; r = (a[1] -= d); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] *= c; a[1] = '\u8a55'; r = (a[1] *= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] *= i; a[1] = '\u8a55'; r = (a[1] *= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] *= l; a[1] = '\u8a55'; r = (a[1] *= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] *= d; a[1] = '\u8a55'; r = (a[1] *= d); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] /= c; a[1] = '\u8a55'; r = (a[1] /= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] /= i; a[1] = '\u8a55'; r = (a[1] /= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] /= l; a[1] = '\u8a55'; r = (a[1] /= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] /= d; a[1] = '\u8a55'; r = (a[1] /= d); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] %= c; a[1] = '\u8a55'; r = (a[1] %= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] %= i; a[1] = '\u8a55'; r = (a[1] %= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] %= l; a[1] = '\u8a55'; r = (a[1] %= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] %= d; a[1] = '\u8a55'; r = (a[1] %= d); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] &= c; a[1] = '\u8a55'; r = (a[1] &= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] &= i; a[1] = '\u8a55'; r = (a[1] &= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] &= l; a[1] = '\u8a55'; r = (a[1] &= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] |= c; a[1] = '\u8a55'; r = (a[1] |= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] |= i; a[1] = '\u8a55'; r = (a[1] |= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] |= l; a[1] = '\u8a55'; r = (a[1] |= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] ^= c; a[1] = '\u8a55'; r = (a[1] ^= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] ^= i; a[1] = '\u8a55'; r = (a[1] ^= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] ^= l; a[1] = '\u8a55'; r = (a[1] ^= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] <<= c; a[1] = '\u8a55'; r = (a[1] <<= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] <<= i; a[1] = '\u8a55'; r = (a[1] <<= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] <<= l; a[1] = '\u8a55'; r = (a[1] <<= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>= c; a[1] = '\u8a55'; r = (a[1] >>= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>= i; a[1] = '\u8a55'; r = (a[1] >>= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>= l; a[1] = '\u8a55'; r = (a[1] >>= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>>= c; a[1] = '\u8a55'; r = (a[1] >>>= c); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>>= i; a[1] = '\u8a55'; r = (a[1] >>>= i); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
        a[0] = '\u8a55'; a[0] >>>= l; a[1] = '\u8a55'; r = (a[1] >>>= l); System.out.println("" + (int) a[0] + " " + (int) a[1] + " " + (int) r);
    }

    static void intElements() {
        int[] a = new int[2];
        int r;
        a[0] = -0x12345679; a[0] += b; a[1] = -0x12345679; r = (a[1] += b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] += i; a[1] = -0x12345679; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] += l; a[1] = -0x12345679; r = (a[1] += l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] += f; a[1] = 1234; r = (a[1] += f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] += d; a[1] = -0x12345679; r = (a[1] += d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] -= b; a[1] = -0x12345679; r = (a[1] -= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] -= i; a[1] = -0x12345679; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] -= l; a[1] = -0x12345679; r = (a[1] -= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] -= f; a[1] = 1234; r = (a[1] -= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] -= d; a[1] = -0x12345679; r = (a[1] -= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] *= b; a[1] = -0x12345679; r = (a[1] *= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] *= i; a[1] = -0x12345679; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] *= l; a[1] = -0x12345679; r = (a[1] *= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] *= f; a[1] = -0x12345679; r = (a[1] *= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] *= d; a[1] = -0x12345679; r = (a[1] *= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] /= b; a[1] = -0x12345679; r = (a[1] /= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] /= i; a[1] = -0x12345679; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] /= l; a[1] = -0x12345679; r = (a[1] /= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] /= f; a[1] = -0x12345679; r = (a[1] /= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] /= d; a[1] = -0x12345679; r = (a[1] /= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] %= b; a[1] = -0x12345679; r = (a[1] %= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] %= i; a[1] = -0x12345679; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] %= l; a[1] = -0x12345679; r = (a[1] %= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] %= f; a[1] = 1234; r = (a[1] %= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] %= d; a[1] = -0x12345679; r = (a[1] %= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] &= b; a[1] = -0x12345679; r = (a[1] &= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] &= i; a[1] = -0x12345679; r = (a[1] &= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] &= l; a[1] = -0x12345679; r = (a[1] &= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] |= b; a[1] = -0x12345679; r = (a[1] |= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] |= i; a[1] = -0x12345679; r = (a[1] |= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] |= l; a[1] = -0x12345679; r = (a[1] |= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] ^= b; a[1] = -0x12345679; r = (a[1] ^= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] ^= i; a[1] = -0x12345679; r = (a[1] ^= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] ^= l; a[1] = -0x12345679; r = (a[1] ^= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] <<= b; a[1] = -0x12345679; r = (a[1] <<= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] <<= i; a[1] = -0x12345679; r = (a[1] <<= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] <<= l; a[1] = -0x12345679; r = (a[1] <<= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>= b; a[1] = -0x12345679; r = (a[1] >>= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>= i; a[1] = -0x12345679; r = (a[1] >>= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>= l; a[1] = -0x12345679; r = (a[1] >>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>>= b; a[1] = -0x12345679; r = (a[1] >>>= b); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>>= i; a[1] = -0x12345679; r = (a[1] >>>= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -0x12345679; a[0] >>>= l; a[1] = -0x12345679; r = (a[1] >>>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void longElements() {
        long[] a = new long[2];
        long r;
        a[0] = -5000000009L; a[0] += c; a[1] = -5000000009L; r = (a[1] += c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] += i; a[1] = -5000000009L; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] += l; a[1] = -5000000009L; r = (a[1] += l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] += f; a[1] = 1234; r = (a[1] += f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] += d; a[1] = -5000000009L; r = (a[1] += d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] -= c; a[1] = -5000000009L; r = (a[1] -= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] -= i; a[1] = -5000000009L; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000043L; a[0] -= l; a[1] = -5000000043L; r = (a[1] -= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] -= f; a[1] = 1234; r = (a[1] -= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] -= d; a[1] = -5000000009L; r = (a[1] -= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] *= c; a[1] = -5000000009L; r = (a[1] *= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] *= i; a[1] = -5000000009L; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] *= l; a[1] = -5000000009L; r = (a[1] *= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] *= f; a[1] = -5000000009L; r = (a[1] *= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] *= d; a[1] = -5000000009L; r = (a[1] *= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] /= c; a[1] = -5000000009L; r = (a[1] /= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] /= i; a[1] = -5000000009L; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] /= l; a[1] = -5000000009L; r = (a[1] /= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] /= f; a[1] = -5000000009L; r = (a[1] /= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] /= d; a[1] = -5000000009L; r = (a[1] /= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] %= c; a[1] = -5000000009L; r = (a[1] %= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] %= i; a[1] = -5000000009L; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] %= l; a[1] = -5000000009L; r = (a[1] %= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234; a[0] %= f; a[1] = 1234; r = (a[1] %= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] %= d; a[1] = -5000000009L; r = (a[1] %= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] &= c; a[1] = -5000000008L; r = (a[1] &= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] &= i; a[1] = -5000000008L; r = (a[1] &= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] &= l; a[1] = -5000000008L; r = (a[1] &= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] |= c; a[1] = -5000000008L; r = (a[1] |= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] |= i; a[1] = -5000000008L; r = (a[1] |= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000008L; a[0] |= l; a[1] = -5000000008L; r = (a[1] |= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000043L; a[0] ^= c; a[1] = -5000000043L; r = (a[1] ^= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000043L; a[0] ^= i; a[1] = -5000000043L; r = (a[1] ^= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000043L; a[0] ^= l; a[1] = -5000000043L; r = (a[1] ^= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] <<= c; a[1] = -5000000009L; r = (a[1] <<= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] <<= i; a[1] = -5000000009L; r = (a[1] <<= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] <<= l; a[1] = -5000000009L; r = (a[1] <<= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>= c; a[1] = -5000000009L; r = (a[1] >>= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>= i; a[1] = -5000000009L; r = (a[1] >>= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>= l; a[1] = -5000000009L; r = (a[1] >>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>>= c; a[1] = -5000000009L; r = (a[1] >>>= c); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>>= i; a[1] = -5000000009L; r = (a[1] >>>= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -5000000009L; a[0] >>>= l; a[1] = -5000000009L; r = (a[1] >>>= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void floatElements() {
        float[] a = new float[2];
        float r;
        a[0] = -12.75f; a[0] += i; a[1] = -12.75f; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] += l; a[1] = -12.75f; r = (a[1] += l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] += f; a[1] = -12.75f; r = (a[1] += f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] += d; a[1] = -12.75f; r = (a[1] += d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] -= i; a[1] = -12.75f; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] -= l; a[1] = -12.75f; r = (a[1] -= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] -= f; a[1] = -12.75f; r = (a[1] -= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] -= d; a[1] = -12.75f; r = (a[1] -= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] *= i; a[1] = -12.75f; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] *= l; a[1] = -12.75f; r = (a[1] *= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] *= f; a[1] = -12.75f; r = (a[1] *= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] *= d; a[1] = -12.75f; r = (a[1] *= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] /= i; a[1] = -12.75f; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] /= l; a[1] = -12.75f; r = (a[1] /= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] /= f; a[1] = -12.75f; r = (a[1] /= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] /= d; a[1] = -12.75f; r = (a[1] /= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345.75f; a[0] %= i; a[1] = -12345.75f; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12345.75f; a[0] %= l; a[1] = -12345.75f; r = (a[1] %= l); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] %= f; a[1] = -12.75f; r = (a[1] %= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = -12.75f; a[0] %= d; a[1] = -12.75f; r = (a[1] %= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void doubleElements() {
        double[] a = new double[2];
        double r;
        a[0] = 1234.5; a[0] += i; a[1] = 1234.5; r = (a[1] += i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] += f; a[1] = 1234.5; r = (a[1] += f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] += d; a[1] = 1234.5; r = (a[1] += d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] -= i; a[1] = 1234.5; r = (a[1] -= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] -= f; a[1] = 1234.5; r = (a[1] -= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] -= d; a[1] = 1234.5; r = (a[1] -= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] *= i; a[1] = 1234.5; r = (a[1] *= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] *= f; a[1] = 1234.5; r = (a[1] *= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] *= d; a[1] = 1234.5; r = (a[1] *= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] /= i; a[1] = 1234.5; r = (a[1] /= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] /= f; a[1] = 1234.5; r = (a[1] /= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] /= d; a[1] = 1234.5; r = (a[1] /= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] %= i; a[1] = 1234.5; r = (a[1] %= i); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] %= f; a[1] = 1234.5; r = (a[1] %= f); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = 1234.5; a[0] %= d; a[1] = 1234.5; r = (a[1] %= d); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void booleanElements() {
        boolean[] a = new boolean[2];
        boolean t = true;
        boolean u = false;
        boolean r;
        a[0] = t; a[0] &= t; a[1] = t; r = (a[1] &= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = t; a[0] |= t; a[1] = t; r = (a[1] |= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = t; a[0] ^= t; a[1] = t; r = (a[1] ^= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = t; a[0] &= u; a[1] = t; r = (a[1] &= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = t; a[0] |= u; a[1] = t; r = (a[1] |= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = t; a[0] ^= u; a[1] = t; r = (a[1] ^= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] &= t; a[1] = u; r = (a[1] &= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] |= t; a[1] = u; r = (a[1] |= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] ^= t; a[1] = u; r = (a[1] ^= t); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] &= u; a[1] = u; r = (a[1] &= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] |= u; a[1] = u; r = (a[1] |= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
        a[0] = u; a[0] ^= u; a[1] = u; r = (a[1] ^= u); System.out.println("" + a[0] + " " + a[1] + " " + r);
    }

    static void wraparounds() {
        char[] c = {65535, 65535};
        short[] s = {32767, 32767};
        int charResult = ++c[0];
        int shortResult = ++s[0];
        c[1]++;
        s[1]++;
        System.out.println(charResult + " " + (int) c[0] + " " + (int) c[1]);
        System.out.println(shortResult + " " + s[0] + " " + s[1]);
        int charDown = --c[0];
        int shortDown = --s[0];
        System.out.println(charDown + " " + (int) c[0] + " " + shortDown + " " + s[0]);
    }

    static void constantOperands() {
        int[] a = {-5, 7};
        long[] l = {-5L};
        byte[] b = {100};
        char[] c = {0};
        a[0] <<= 33L;
        l[0] >>>= 65L;
        b[0] *= 1.5;
        c[0] -= 1;
        System.out.println(a[0] + " " + l[0] + " " + b[0] + " " + (int) c[0]);
        a[1] += 1L;
        System.out.println(a[1]);
    }

    public static void main(String[] args) {
        byteElements();
        shortElements();
        charElements();
        intElements();
        longElements();
        floatElements();
        doubleElements();
        booleanElements();
        wraparounds();
        constantOperands();
    }
}
